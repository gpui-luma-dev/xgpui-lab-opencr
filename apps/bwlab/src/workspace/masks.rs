//! One local adjustment. The session selects the target and the viewport draws its handles.
use std::sync::Arc;
use lucide_svg_static::Icon;
use gpui::{RenderImage, StyledImage, App, Context, Entity, div, prelude::*, px};
use opencr_core::{
    editor::{Edit, MaskEdit, Update},
    engine::gradient::{GradientMask, Shape, Ellipse},
    viewport::{Viewport, gradient_thumbnail},
};
use xgpui_luma::{
    controls::{button::Button, slider::Slider, toggle::Toggle},
    prelude::HasPresenter,
    theme::LumaChrome,
};
use xgpui_luma_look_radix::{self as radix, Look};
use super::{Workspace, controls::text_button};

struct Preview {
    key: (Shape, bool, [u32; 2]),
    image: Arc<RenderImage>,
}

pub(super) struct Masks {
    preview: Option<Preview>,
    examples: [Arc<RenderImage>; 2],
    linear: Entity<Button>,
    radial: Entity<Button>,
    edit: Entity<Button>,
    done: Entity<Button>,
    show: Entity<Button>,
    hide: Entity<Button>,
    invert: Toggle,
    remove: Entity<Button>,
    exposure: Slider,
    rotation: Slider,
    feather: Slider,
}

impl Masks {
    pub fn new(look: &Look, cx: &mut Context<Workspace>) -> Self {
        let mut add = |id, label, shape| {
            text_button(id, label, look)
                .icon(Icon::Plus)
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| {
                        v.apply_edit(Edit::Mask(MaskEdit::Create(shape)), cx);
                        v.edit_gradient(true, cx);
                    })
                })
                .spawn(cx)
        };
        let shapes = [GradientMask::default().shape, Shape::Radial(Ellipse::default())];
        let examples = shapes.map(|shape| gradient_thumbnail(shape, false, [96, 64]));
        let linear = add("mask-add", "Linear gradient", shapes[0]);
        let radial = add("mask-add-radial", "Radial gradient", shapes[1]);
        let mut toggle = |id, label, active| {
            text_button(id, label, look)
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| v.edit_gradient(active, cx));
                })
                .spawn(cx)
        };
        let edit = toggle("mask-edit", "Edit", true);
        let done = toggle("mask-done", "Done", false);
        let mut overlay = |id, icon, visible| {
            text_button(id, "Overlay", look)
                .icon(icon)
                .size(radix::ButtonSize::One)
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| v.set_gradient_overlay(visible, cx));
                })
                .spawn(cx)
        };
        let show = overlay("mask-show", Icon::EyeOff, true);
        let hide = overlay("mask-hide", Icon::Eye, false);
        let invert = radix::Toggle::new("mask-invert")
            .look(look)
            .size(radix::ButtonSize::One)
            .accent()
            .label("Invert")
            .on_value_changed(cx, |this: &mut Workspace, inverted, cx| {
                this.viewport.update(cx, |v, cx| {
                    v.apply_edit(Edit::Mask(MaskEdit::Inverted(inverted)), cx);
                });
            })
            .spawn(cx);
        let remove = text_button("mask-remove", "Remove", look)
            .size(radix::ButtonSize::One)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| v.apply_edit(Edit::Mask(MaskEdit::Remove), cx));
            })
            .spawn(cx);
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
        let exposure = slider("mask-exposure", -50.0..50.0, 0., |v| MaskEdit::Exposure(v / 10.));
        let rotation = slider("mask-rotation", -180.0..180.0, 0., MaskEdit::Rotation);
        let feather = slider("mask-feather", 0.0..100.0, 50., |v| MaskEdit::Feather(v / 100.));
        Self {
            preview: None,
            examples,
            linear,
            radial,
            edit,
            done,
            show,
            hide,
            invert,
            remove,
            exposure,
            rotation,
            feather,
        }
    }

    pub fn sync(&mut self, enabled: bool, mask: Option<GradientMask>, size: Option<[u32; 2]>, cx: &mut App) {
        let key = mask.zip(size).map(|(m, size)| (m.shape, m.inverted, size));
        if self.preview.as_ref().map(|p| p.key) != key {
            if let Some(previous) = self.preview.take() {
                cx.drop_image(previous.image, None);
            }
            self.preview = key.map(|(shape, inverted, size)| Preview {
                key: (shape, inverted, size),
                image: gradient_thumbnail(shape, inverted, size),
            });
        }
        let mask = mask.unwrap_or_default();
        for button in [&self.linear, &self.radial, &self.remove] {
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
        sync(&self.exposure, mask.exposure * 10.);
        if let Shape::Radial(e) = mask.shape {
            sync(&self.rotation, e.angle);
            sync(&self.feather, e.feather * 100.);
        }
    }

    pub fn view(&self, chrome: &LumaChrome, look: &Look, v: &Viewport) -> impl IntoElement + use<> {
        let body = div().flex().flex_col().gap(px(4.)).text_size(px(12.)).text_color(chrome.body_text);
        if !v.has_image() {
            return body.text_color(chrome.muted_text).child("Open a photo to add a mask.");
        }
        let thumbnail = |image: &Arc<RenderImage>| {
            gpui::img(image.clone())
                .w(px(48.))
                .h(px(32.))
                .rounded(px(4.))
                .bg(gpui::black())
                .object_fit(gpui::ObjectFit::Contain)
        };
        let card = || {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(7.))
                .border_1()
                .border_color(chrome.border)
                .rounded(px(super::style::RADIUS))
                .bg(chrome.content_background)
        };
        let Some(mask) = v.adjustments().gradient_mask else {
            return body.gap(px(8.)).child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Add a mask")).children(
                self.examples.iter().zip([&self.linear, &self.radial]).map(|(image, button)| {
                    card().flex_row().items_center().gap(px(10.)).child(thumbnail(image)).child(button.clone())
                }),
            );
        };
        let editing = v.gradient_active();
        let title = match mask.shape {
            Shape::Linear { .. } => "Linear gradient",
            Shape::Radial(_) => "Radial gradient",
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
        let accent = look.resolve_role(radix::SemanticRole::Focus).hsla();
        let summary = match mask.shape {
            Shape::Linear { .. } => format!("{:+.1} EV", mask.exposure),
            Shape::Radial(e) => format!("Feather {:.0}%", e.feather * 100.),
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .when_some(self.preview.as_ref(), |row, p| {
                row.child(thumbnail(&p.image).debug_selector(|| "mask-thumbnail".into()))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                    .child(div().text_size(px(11.)).text_color(chrome.muted_text).child(summary)),
            )
            .child(if editing { self.done.clone() } else { self.edit.clone() });
        let actions = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(div().debug_selector(|| "mask-invert".into()).child(self.invert.clone()))
            .child(if v.gradient_overlay_visible() {
                self.hide.clone()
            } else {
                self.show.clone()
            })
            .child(div().flex_1())
            .child(self.remove.clone());
        body.child(
            card()
                .when(editing, |c| c.border_color(accent).bg(accent.opacity(0.08)))
                .child(header)
                .child(actions),
        )
        .child(row("mask-exposure", "Exposure", &self.exposure, format!("{:+.1} EV", mask.exposure)))
        .when_some(
            match mask.shape {
                Shape::Radial(e) => Some(e),
                _ => None,
            },
            |body, e| {
                body.child(row("mask-feather", "Feather", &self.feather, format!("{:.0}%", e.feather * 100.)))
                    .child(row("mask-rotation", "Rotation", &self.rotation, format!("{:.0}°", e.angle)))
            },
        )
    }
}
