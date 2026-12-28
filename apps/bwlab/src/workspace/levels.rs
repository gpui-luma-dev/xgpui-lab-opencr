//! Levels is a view of the input histogram. Luma buttons own the drag handles and keyboard focus.
use gpui::{
    Bounds, Context, DragMoveEvent, Empty, Entity, Hsla, IntoElement, KeyDownEvent, PathBuilder, Pixels, Window,
    canvas, div, fill, point, prelude::*, px, relative, size,
};
use lucide_svg_static::Icon;
use opencr_core::{
    engine::{
        histogram::Histogram,
        levels::{Handle, Levels},
    },
    histogram_view::paint_channel,
    viewport::Viewport,
};
use xgpui_luma::{
    controls::{button::Button, button_family::ButtonFamilyRole},
    prelude::HasPresenter,
    theme::LumaChrome,
};
use xgpui_luma_look_radix as radix;
use super::{Workspace, controls::icon_button};
use Handle::*;

pub(super) struct Editor {
    pub reset: Entity<Button>,
    handles: Vec<(Handle, bool, Entity<Button>)>,
}

fn vertical(handle: Handle) -> bool {
    matches!(handle, Shadows | Highlights)
}

impl Editor {
    pub fn new(look: &radix::Look, cx: &mut Context<Workspace>) -> Self {
        let reset = icon_button("levels-reset", Icon::RotateCcw, look)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| v.set_levels(Levels::default(), cx));
            })
            .spawn(cx);
        let handles = [
            (Black, false, "levels-low"),
            (Shadows, false, "levels-shadows"),
            (Highlights, false, "levels-highlights"),
            (White, false, "levels-high"),
            (Black, true, "levels-black"),
            (Middle, true, "levels-middle"),
            (White, true, "levels-white"),
        ]
        .into_iter()
        .map(|(h, marker, id)| {
            let owner = cx.weak_entity();
            let button = radix::Button::new(id)
                .look(look)
                .content_only()
                .role(ButtonFamilyRole::Icon)
                .face_height(18.)
                .content(move |_, _| {
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            paint_handle(bounds, h, marker, window);
                        },
                    )
                    .size(px(16.))
                })
                .with_template_modifier(move |root, _| {
                    let workspace = owner.clone();
                    root.debug_selector(move || id.into())
                        .size(px(18.))
                        .p_0()
                        .when_else(vertical(h), |root| root.cursor_row_resize(), |root| root.cursor_col_resize())
                        .on_drag(h, |_, _, _, cx| cx.new(|_| Empty))
                        .on_key_down(move |event: &KeyDownEvent, _, cx| {
                            let delta = match event.keystroke.key.as_str() {
                                "left" | "down" => -1.,
                                "right" | "up" => 1.,
                                _ => return,
                            };
                            let _ = workspace.update(cx, |this, cx| {
                                let value = this.viewport.read(cx).levels().point(h)[usize::from(vertical(h))];
                                this.move_level(h, value + delta / 255., cx);
                            });
                            cx.stop_propagation();
                        })
                })
                .spawn(cx);
            (h, marker, button)
        })
        .collect();
        Self { reset, handles }
    }

    pub fn view(&self, view: &Viewport, chrome: &LumaChrome, cx: &Context<Workspace>) -> impl IntoElement {
        let levels = view.levels();
        let counts = view.levels_input().cloned();
        let ink = chrome.body_text;
        let handles = self.handles.iter().map(|(handle, marker, button)| {
            let [x, y] = levels.point(*handle);
            div()
                .absolute()
                .size(px(18.))
                .left(relative(x))
                .top(relative(if *marker { 1. } else { 1. - y }))
                .ml(px(-9.))
                .mt(px(if *marker { 7. } else { -9. }))
                .child(button.clone())
        });
        div().size_full().px(px(5.)).pt(px(4.)).pb(px(26.)).child(
            div()
                .relative()
                .size_full()
                .debug_selector(|| "levels-graph".into())
                .bg(chrome.content_background)
                .on_drag_move(cx.listener(|this, event: &DragMoveEvent<Handle>, _, cx| {
                    let handle = *event.drag(cx);
                    let offset = event.event.position - event.bounds.origin;
                    let value = if vertical(handle) {
                        1. - offset.y.as_f32() / event.bounds.size.height.as_f32()
                    } else {
                        offset.x.as_f32() / event.bounds.size.width.as_f32()
                    };
                    this.move_level(handle, value, cx);
                }))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            paint_graph(bounds, counts.as_deref(), levels, ink, window);
                        },
                    )
                    .size_full(),
                )
                .children(handles),
        )
    }
}

impl Workspace {
    fn move_level(&mut self, handle: Handle, value: f32, cx: &mut Context<Self>) {
        self.viewport.update(cx, |v, cx| {
            let mut levels = v.levels();
            levels.move_to(handle, value);
            v.set_levels(levels, cx);
        });
    }
}

fn paint_graph(bounds: Bounds<Pixels>, counts: Option<&Histogram>, levels: Levels, ink: Hsla, window: &mut Window) {
    let w = bounds.size.width;
    let h = bounds.size.height;
    let at = |x: f32, y: f32| point(bounds.left() + w * x, bounds.bottom() - h * y);
    for i in 0..=4 {
        let t = i as f32 / 4.;
        window.paint_quad(fill(Bounds::new(at(t, 1.), size(px(1.), h)), ink.opacity(0.17)));
        window.paint_quad(fill(Bounds::new(at(0., t), size(w, px(1.))), ink.opacity(0.17)));
    }
    if let Some(counts) = counts {
        let bins = &counts.channels[3];
        let peak = bins[1..255].iter().copied().max().unwrap_or(1);
        paint_channel(bins, peak, bounds, ink.opacity(0.26), false, window);
    }
    for i in 1..32 {
        let height = if i % 4 == 0 { 16. } else { 8. };
        window.paint_quad(fill(Bounds::new(at(i as f32 / 32., 0.), size(px(1.), px(height))), ink.opacity(0.13)));
    }
    let mut path = PathBuilder::stroke(px(2.5));
    path.move_to(at(0., 0.));
    for (i, y) in levels.table().into_iter().enumerate().skip(1) {
        path.line_to(at(i as f32 / 255., f32::from(y) / 255.));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, ink.opacity(0.7));
    }
}

fn paint_handle(bounds: Bounds<Pixels>, handle: Handle, marker: bool, window: &mut Window) {
    let center = bounds.center();
    if !marker {
        window.paint_quad(gpui::quad(
            Bounds::new(center - point(px(6.5), px(6.5)), size(px(13.), px(13.))),
            px(6.5),
            gpui::white(),
            px(1.),
            gpui::black().opacity(0.5),
            gpui::BorderStyle::Solid,
        ));
        return;
    }
    let tone = match handle {
        Black => 0.,
        White => 1.,
        _ => 0.5,
    };
    for stroke in [false, true] {
        let mut path = if stroke {
            PathBuilder::stroke(px(1.))
        } else {
            PathBuilder::fill()
        };
        path.move_to(center - point(px(0.), px(6.)));
        for (x, y) in [(5., -1.), (5., 5.), (-5., 5.), (-5., -1.)] {
            path.line_to(center + point(px(x), px(y)));
        }
        path.close();
        if let Ok(path) = path.build() {
            window.paint_path(path, gpui::hsla(0., 0., if stroke { 0.35 } else { tone }, 1.));
        }
    }
}
