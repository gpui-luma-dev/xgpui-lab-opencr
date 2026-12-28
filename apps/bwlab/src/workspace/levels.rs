//! Levels is a view of the input histogram. Luma buttons own the drag handles and keyboard focus.
use gpui::{
    Bounds, Context, DragMoveEvent, Empty, Entity, Hsla, IntoElement, KeyDownEvent, Pixels, Window, canvas, div,
    prelude::*, px, relative,
};
use xgpui_curve::{
    geom::{Affine, BezPath, Point, circle_path},
    gpui_paint::{bounds_transform, stroke_path, fill_path},
    series::{series_path, SeriesCurve},
};
use xgpui_luma_plot::{
    AreaLayer, AreaPresentation, CartesianChartBuilder, ChartMetrics, Dataset, GridPresentation, LegendPresentation,
    NumericScale, Sample, Series,
};
use lucide_svg_static::Icon;
use opencr_core::{
    engine::{
        histogram::{Histogram, BINS},
        levels::{Handle, Levels},
    },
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
        let counts = view.levels_input().map(AsRef::as_ref);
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
                    let pos = event.event.position;
                    let p = plot_transform(event.bounds).inverse()
                        * Point::new(pos.x.as_f32().into(), pos.y.as_f32().into());
                    let value = if vertical(handle) { p.y } else { p.x } as f32;
                    this.move_level(handle, value, cx);
                }))
                .child(div().absolute().inset_0().child(histogram(counts, ink)))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            paint_graph(bounds, levels, ink, window);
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

fn histogram(counts: Option<&Histogram>, ink: Hsla) -> impl IntoElement + use<> {
    let bins = counts.map_or(&[0; BINS], |h| &h.channels[3]);
    let peak = bins[1..BINS - 1].iter().copied().max().unwrap_or(1).max(1);
    let samples = bins
        .iter()
        .enumerate()
        .map(|(i, &count)| {
            Sample::new(i as f64 / (BINS - 1) as f64, (f64::from(count) / f64::from(peak)).sqrt().min(1.))
        })
        .collect::<Vec<_>>();
    let data = Dataset::new().with_series(Series::new("luma", "Luminance", samples)).expect("one input series");
    let scale = || NumericScale::new().domain(0.0..=1.).tick_values([0., 0.25, 0.5, 0.75, 1.]);
    CartesianChartBuilder::new(data)
        .id("levels-input")
        .x_scale(scale())
        .y_scale(scale())
        .axes([])
        .legend(LegendPresentation { visible: false, text_color: ink })
        .metrics(ChartMetrics { plot_padding: px(0.), ..Default::default() })
        .grid(GridPresentation::new(ink.opacity(0.17)))
        .area(AreaLayer::new("luma"))
        .area_style("luma", AreaPresentation::new(ink.opacity(0.26)))
        .build()
}

fn plot_transform(bounds: Bounds<Pixels>) -> Affine {
    bounds_transform(bounds) * Affine::new([1., 0., 0., -1., 0., 1.])
}

fn tone_path(levels: Levels) -> BezPath {
    let knots = levels.knots();
    let mut path = series_path(&knots, SeriesCurve::MonotoneX);
    // Hold outside the knot domain without changing the interpolation tangents.
    if knots[0].x > 0. {
        path.move_to((0., 0.));
        path.line_to(knots[0]);
    }
    if knots[4].x < 1. {
        path.move_to(knots[4]);
        path.line_to((1., 1.));
    }
    path
}

fn paint_graph(bounds: Bounds<Pixels>, levels: Levels, ink: Hsla, window: &mut Window) {
    let transform = plot_transform(bounds);
    let mut ticks = BezPath::new();
    for i in 1..32 {
        let height = if i % 4 == 0 { 16. } else { 8. };
        let p = transform * Point::new(f64::from(i) / 32., 0.);
        ticks.move_to(p);
        ticks.line_to((p.x, p.y + height));
    }
    if let Some(path) = stroke_path(&ticks, Affine::IDENTITY, 1.) {
        window.paint_path(path, ink.opacity(0.13));
    }
    if let Some(path) = stroke_path(&tone_path(levels), transform, 2.5) {
        window.paint_path(path, ink.opacity(0.7));
    }
}

fn paint_handle(bounds: Bounds<Pixels>, handle: Handle, marker: bool, window: &mut Window) {
    let center = bounds.center();
    let transform = Affine::translate((f64::from(center.x.as_f32()), f64::from(center.y.as_f32())));
    let (shape, fill, border) = if marker {
        let mut path = BezPath::new();
        path.move_to((0., -6.));
        for corner in [(5., -1.), (5., 5.), (-5., 5.), (-5., -1.)] {
            path.line_to(corner);
        }
        path.close_path();
        let tone = match handle {
            Black => 0.,
            White => 1.,
            _ => 0.5,
        };
        (path, gpui::hsla(0., 0., tone, 1.), gpui::hsla(0., 0., 0.35, 1.))
    } else {
        (circle_path((0., 0.), 6.5, 0.1), gpui::white(), gpui::black().opacity(0.5))
    };
    if let Some(path) = fill_path(&shape, transform) {
        window.paint_path(path, fill);
    }
    if let Some(path) = stroke_path(&shape, transform, 1.) {
        window.paint_path(path, border);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn levels_path_matches_engine_even_with_clipping_and_uneven_knots() {
        let mut levels = Levels::default();
        for (handle, value) in [(Black, 0.13), (White, 0.9), (Middle, 0.7), (Shadows, 0.), (Highlights, 0.96)] {
            levels.move_to(handle, value);
            let curve = levels.curve();
            for segment in tone_path(levels).segments() {
                for i in 0..=32 {
                    let p = segment.eval(f64::from(i) / 32.);
                    assert!((p.y - curve.eval(p.x)).abs() < 1e-9, "{p:?}");
                }
            }
        }
    }
}
