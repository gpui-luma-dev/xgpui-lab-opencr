//! The selected mask owns the editing controls. Other rows stay in compositing order.
use std::sync::Arc;
use lucide_svg_static::Icon;
use gpui::{RenderImage, StyledImage, App, Context, Entity, div, prelude::*, px};
use opencr_core::{
    editor::{Edit, MaskEdit, Update},
    engine::gradient::{GradientMask, Shape, Ellipse, GradientLayers, MASK_SLOTS},
    viewport::{Viewport, gradient_thumbnail},
};
use xgpui_luma::{
    controls::{button::Button, slider::Slider, toggle::Toggle, tooltip::Tooltip},
    infra::{icon::lucide_icon, attachments::TooltipEntityExt},
    prelude::HasPresenter,
    theme::LumaChrome,
};
use xgpui_luma_look_radix::{self as radix, Look};
use super::{
    Workspace,
    controls::{text_button, icon_button},
};

pub(super) type Slots = [Option<GradientMask>; MASK_SLOTS];

pub(super) fn examples() -> Slots {
    let radial = |center, radii, feather| {
        Some(GradientMask { shape: Shape::Radial(Ellipse { center, radii, feather, angle: 0. }), ..Default::default() })
    };
    [
        radial([0.32, 0.43], [0.25, 0.32], 0.35),
        Some(GradientMask::default()),
        radial([0.73, 0.62], [0.18, 0.23], 0.65),
    ]
}

#[derive(Clone)]
struct Preview {
    key: (Shape, bool, [u32; 2]),
    image: Arc<RenderImage>,
    coverage: u8,
}

pub(super) struct Masks {
    previews: [Option<Preview>; MASK_SLOTS],
    select: [Entity<Button<Option<Preview>>>; MASK_SLOTS],
    add: [Entity<Button>; 2],
    selected: usize,
    linear: Entity<Button>,
    radial: Entity<Button>,
    edit: Entity<Button>,
    done: Entity<Button>,
    overlay: Toggle,
    blue: Look,
    details: Entity<Button<u8>>,
    expanded: bool,
    invert: Toggle,
    remove: Entity<Button>,
    rotation: Slider,
    feather: Slider,
}

fn thumbnail(image: &Arc<RenderImage>) -> gpui::Img {
    gpui::img(image.clone())
        .w(px(44.))
        .h(px(30.))
        .rounded(px(4.))
        .bg(gpui::black())
        .object_fit(gpui::ObjectFit::Contain)
}

impl Masks {
    pub fn new(look: &Look, cx: &mut Context<Workspace>) -> Self {
        let mut add = |id: &'static str, label: &'static str, hint: &'static str, shape| {
            let image = gradient_thumbnail(shape, false, [96, 64]);
            text_button(id, label, look)
                .face_height(50.)
                .with_template_modifier(|root, _| root.w_full())
                .content(move |model, _| {
                    let color = model.foreground();
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .gap(px(9.))
                        .text_color(color)
                        .child(thumbnail(&image))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .line_height(px(16.))
                                .child(
                                    div()
                                        .debug_selector(move || format!("{id}-name"))
                                        .text_size(px(12.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .child(label),
                                )
                                .child(div().text_size(px(11.)).text_color(color.opacity(0.72)).child(hint)),
                        )
                        .child(div().debug_selector(move || format!("{id}-plus")).child(lucide_icon(
                            Icon::Plus,
                            color,
                            14.,
                        )))
                })
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| {
                        v.add_gradient(shape, cx);
                    })
                })
                .spawn(cx)
        };
        let linear = add("mask-add", "Linear gradient", "Drag to set direction", GradientMask::default().shape);
        let radial =
            add("mask-add-radial", "Radial gradient", "Drag to draw an oval", Shape::Radial(Ellipse::default()));
        let add = [
            ("mask-more-linear", "+ Linear", GradientMask::default().shape),
            ("mask-more-radial", "+ Radial", Shape::Radial(Ellipse::default())),
        ]
        .map(|(id, title, shape)| {
            text_button(id, title, look)
                .size(radix::ButtonSize::One)
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| v.add_gradient(shape, cx))
                })
                .spawn(cx)
        });
        let select = std::array::from_fn(|index| {
            radix::Button::new(format!("mask-select-{index}"))
                .typed(None::<Preview>)
                .look(look)
                .gray()
                .outline()
                .face_height(42.)
                .with_template_modifier(move |root, _| {
                    root.w_full().debug_selector(move || format!("mask-select-{index}"))
                })
                .content(move |model, _| {
                    let row = div().flex().w_full().items_center().gap(px(7.)).text_color(model.foreground());
                    let Some(preview) = &model.data else { return row };
                    let name = match preview.key.0 {
                        Shape::Linear { .. } => "Linear",
                        Shape::Radial(_) => "Radial",
                    };
                    row.child(thumbnail(&preview.image))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .line_height(px(15.))
                                .child(div().text_size(px(12.)).child(format!("{name} Mask {}", index + 1)))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(model.foreground().opacity(0.7))
                                        .child(format!("{}% coverage", preview.coverage)),
                                ),
                        )
                        .child(lucide_icon(Icon::Pencil, model.foreground(), 13.))
                })
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| v.select_gradient(index, cx))
                })
                .spawn(cx)
                .tooltip(Tooltip::new(format!("Edit mask {}", index + 1)), cx)
        });
        let blue = look.fork();
        blue.set_palettes(radix::Accent::Blue, radix::Gray::Gray);
        let mut toggle = |id, label, active| {
            let palette = blue.clone();
            text_button(id, label, &blue)
                .content_only()
                .role(xgpui_luma::controls::button_family::ButtonFamilyRole::Icon)
                .size(radix::ButtonSize::One)
                .content(move |model, _| {
                    if active {
                        return lucide_icon(Icon::Pencil, model.foreground(), 13.).into_any_element();
                    }
                    let color = palette.resolve_step(radix::ScaleFamily::Color, 9).hsla();
                    div()
                        .size(px(13.))
                        .rounded_full()
                        .bg(color.opacity(0.22))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().size(px(6.)).rounded_full().bg(color))
                        .into_any_element()
                })
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| v.edit_gradient(active, cx));
                })
                .spawn(cx)
                .tooltip(Tooltip::new(label), cx)
        };
        let edit = toggle("mask-edit", "Edit mask", true);
        let done = toggle("mask-done", "Finish editing mask", false);
        let overlay = radix::Toggle::new("mask-overlay")
            .look(&blue)
            .size(radix::ButtonSize::One)
            .accent()
            .content(|model, _| {
                let icon = if model.data.selected { Icon::Eye } else { Icon::EyeOff };
                lucide_icon(icon, model.foreground(), 14.)
            })
            .on_value_changed(cx, |this: &mut Workspace, visible, cx| {
                this.viewport.update(cx, |v, cx| v.set_gradient_overlay(visible, cx));
            })
            .spawn(cx)
            .tooltip(Tooltip::new("Show or hide mask overlay"), cx);
        let details = radix::Button::new("mask-details")
            .typed(50u8)
            .look(look)
            .gray()
            .outline()
            .size(radix::ButtonSize::One)
            .content(|model, _| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(11.))
                    .child(lucide_icon(Icon::CircleDashed, model.foreground(), 12.))
                    .child(format!("Feather {}%", model.data))
            })
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.masks.expanded = !this.masks.expanded;
                cx.notify();
            })
            .spawn(cx)
            .tooltip(Tooltip::new("Feather and rotation"), cx);
        let invert = radix::Toggle::new("mask-invert")
            .look(look)
            .size(radix::ButtonSize::One)
            .gray()
            .content(|model, _| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .text_size(px(11.))
                    .child(lucide_icon(Icon::Blend, model.foreground(), 12.))
                    .child("Invert")
            })
            .on_value_changed(cx, |this: &mut Workspace, inverted, cx| {
                this.viewport.update(cx, |v, cx| {
                    v.apply_edit(Edit::Mask(MaskEdit::Inverted(inverted)), cx);
                });
            })
            .spawn(cx);
        let remove = icon_button("mask-remove", Icon::Trash, look)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| v.apply_edit(Edit::Mask(MaskEdit::Remove), cx));
            })
            .spawn(cx)
            .tooltip(Tooltip::new("Remove mask"), cx);
        let mut slider = |id, range, initial, edit: fn(f32) -> MaskEdit| {
            radix::Slider::new(id)
                .look(look)
                .range(range)
                .step(1.)
                .value(initial)
                .on_event(cx, move |this: &mut Workspace, event, cx| {
                    this.slider_event(super::Tool::MaskSlider, event, |value| Update::Gradient(edit(value)), cx);
                })
                .spawn(cx)
        };
        let rotation = slider("mask-rotation", -180.0..180.0, 0., MaskEdit::Rotation);
        let feather = slider("mask-feather", 0.0..100.0, 50., |v| MaskEdit::Feather(v / 100.));
        Self {
            previews: Default::default(),
            select,
            add,
            selected: 0,
            linear,
            radial,
            edit,
            done,
            overlay,
            blue,
            details,
            expanded: false,
            invert,
            remove,
            rotation,
            feather,
        }
    }

    pub fn sync(
        &mut self,
        enabled: bool,
        layers: GradientLayers,
        mask: Option<GradientMask>,
        size: Option<[u32; 2]>,
        visible: bool,
        cx: &mut App,
    ) {
        self.overlay.update(cx, |toggle, cx| toggle.set_data(visible, cx));
        if self.selected != layers.selected() || !matches!(mask.map(|m| m.shape), Some(Shape::Radial(_))) {
            self.expanded = false;
        }
        self.selected = layers.selected();
        for (i, entry) in layers.ordered(mask).into_iter().enumerate() {
            let key = entry.map(|m| (m.shape, m.inverted, size.unwrap_or([96, 64])));
            if self.previews[i].as_ref().map(|p| p.key) != key {
                if let Some(previous) = self.previews[i].take() {
                    cx.drop_image(previous.image, None);
                }
                self.previews[i] = key.map(|(shape, inverted, size)| {
                    let image = gradient_thumbnail(shape, inverted, size);
                    // Average the grayscale weights to estimate the selected area, including soft edges.
                    let pixels = image.as_bytes(0).unwrap();
                    let sum: u32 = pixels.chunks_exact(4).map(|p| u32::from(p[0])).sum();
                    let coverage = (100. * sum as f32 / (255. * (pixels.len() / 4) as f32)).round() as u8;
                    Preview { key: (shape, inverted, size), image, coverage }
                });
                self.select[i].update(cx, |button, cx| button.set_data(self.previews[i].clone(), cx));
            }
            self.select[i].update(cx, |button, cx| button.set_enabled(enabled, cx));
        }
        let mask = mask.unwrap_or_default();
        for button in [&self.linear, &self.radial, &self.remove, &self.add[0], &self.add[1]] {
            button.update(cx, |button, cx| button.set_enabled(enabled, cx));
        }
        self.invert.update(cx, |toggle, cx| {
            toggle.set_enabled(enabled, cx);
            toggle.set_data(mask.inverted, cx);
        });
        let mut sync = |slider: &Slider, value: f32| {
            slider.update(cx, |s, cx| {
                s.set_enabled(enabled, cx);
                if s.value() != value.round() {
                    s.set_value(value.round(), cx);
                }
            })
        };
        if let Shape::Radial(e) = mask.shape {
            sync(&self.rotation, e.angle);
            sync(&self.feather, e.feather * 100.);
            self.details.update(cx, |button, cx| button.set_data((e.feather * 100.).round() as u8, cx));
        }
    }

    pub fn sync_theme(&self, look: &Look) {
        self.blue.set_mode(look.mode());
    }

    pub fn view(&self, chrome: &LumaChrome, v: &Viewport) -> impl IntoElement + use<> {
        let body = div().flex().flex_col().gap(px(4.)).text_size(px(12.)).text_color(chrome.body_text);
        if !v.has_image() {
            return body
                .children(
                    self.select
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| self.previews[*i].is_some())
                        .map(|(_, button)| button.clone()),
                )
                .child(div().text_color(chrome.muted_text).child("Open a photo to edit masks."));
        }
        let card = || {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(6.))
                .border_1()
                .border_color(chrome.border)
                .rounded(px(super::style::RADIUS))
                .bg(chrome.content_background)
        };
        let Some(mask) = v.adjustments().gradient_mask else {
            return body
                .gap(px(6.))
                .child(div().text_color(chrome.muted_text).child("Add a mask"))
                .child(self.linear.clone())
                .child(self.radial.clone());
        };
        let mut body = body;
        let count = self.previews.iter().flatten().count();
        for (i, preview) in self.previews.iter().enumerate() {
            if i != self.selected {
                if preview.is_some() {
                    body = body.child(self.select[i].clone());
                }
                continue;
            }
            let editing = v.gradient_active();
            let title = match mask.shape {
                Shape::Linear { .. } => "Linear Mask",
                Shape::Radial(_) => "Radial Mask",
            };
            let row = |id: &'static str, label: &'static str, slider: &Slider, value: String| {
                div()
                    .flex()
                    .items_center()
                    .h(px(24.))
                    .gap(px(6.))
                    .child(div().w(px(54.)).child(label))
                    .child(div().debug_selector(move || id.into()).flex_1().min_w_0().child(slider.clone()))
                    .child(div().w(px(54.)).text_right().child(value))
            };
            let accent = self.blue.resolve_step(radix::ScaleFamily::Color, 9).hsla();
            let status = if editing { "Edit" } else { "Mask" };
            let summary = preview.as_ref().map(|p| format!("{status} · {}%", p.coverage));
            let visible = v.gradient_overlay_visible();
            let header = div()
                .flex()
                .items_center()
                .gap(px(5.))
                .when_some(preview.as_ref(), |row, p| {
                    row.child(thumbnail(&p.image).debug_selector(|| "mask-thumbnail".into()))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .line_height(px(15.))
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(format!("{title} {}", i + 1)))
                        .when_some(summary, |col, summary| {
                            col.child(div().text_size(px(11.)).text_color(chrome.muted_text).child(summary))
                        }),
                )
                .child(if editing { self.done.clone() } else { self.edit.clone() })
                .child(
                    div()
                        .debug_selector(move || {
                            if visible {
                                "mask-hide".into()
                            } else {
                                "mask-show".into()
                            }
                        })
                        .child(self.overlay.clone()),
                );
            let actions = div()
                .flex()
                .items_center()
                .gap(px(2.))
                .justify_between()
                .child(div().debug_selector(|| "mask-invert".into()).child(self.invert.clone()))
                .when(matches!(mask.shape, Shape::Radial(_)), |row| {
                    row.child(div().debug_selector(|| "mask-details".into()).child(self.details.clone()))
                })
                .child(self.remove.clone());
            body = body
                .child(
                    card()
                        .debug_selector(|| "mask-card".into())
                        .when(editing, |c| c.border_color(accent.opacity(0.65)).bg(accent.opacity(0.10)))
                        .child(header)
                        .child(actions),
                )
                .when_some(
                    match mask.shape {
                        Shape::Radial(e) if self.expanded => Some(e),
                        _ => None,
                    },
                    |body, e| {
                        body.child(row("mask-feather", "Feather", &self.feather, format!("{:.0}%", e.feather * 100.)))
                            .child(row("mask-rotation", "Rotation", &self.rotation, format!("{:.0}°", e.angle)))
                    },
                );
        }
        body.when(count < MASK_SLOTS, |body| body.child(div().flex().gap(px(5.)).children(self.add.iter().cloned())))
    }
}
