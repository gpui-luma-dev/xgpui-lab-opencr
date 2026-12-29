//! One local adjustment. The session selects the target and the viewport draws its handles.
use gpui::{App, Context, Entity, div, prelude::*, px};
use opencr_core::{
    engine::gradient::{GradientMask, Shape, Ellipse},
    viewport::Viewport,
};
use xgpui_luma::{
    controls::{button::Button, slider::Slider, toggle::Toggle},
    prelude::HasPresenter,
    theme::LumaChrome,
};
use xgpui_luma_look_radix::{self as radix, Look};
use super::{Workspace, controls::text_button};

pub(super) struct Masks {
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
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| {
                        v.set_gradient_mask(Some(GradientMask { shape, ..Default::default() }), cx);
                        v.edit_gradient(true, cx);
                    })
                })
                .spawn(cx)
        };
        let linear = add("mask-add", "Add linear gradient", GradientMask::default().shape);
        let radial = add("mask-add-radial", "Add radial gradient", Shape::Radial(Ellipse::default()));
        let mut toggle = |id, label, active| {
            text_button(id, label, look)
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| v.edit_gradient(active, cx));
                })
                .spawn(cx)
        };
        let edit = toggle("mask-edit", "Edit", true);
        let done = toggle("mask-done", "Done", false);
        let mut overlay = |id, label, visible| {
            text_button(id, label, look)
                .size(radix::ButtonSize::One)
                .on_activate(cx, move |this: &mut Workspace, cx| {
                    this.viewport.update(cx, |v, cx| v.set_gradient_overlay(visible, cx));
                })
                .spawn(cx)
        };
        let show = overlay("mask-show", "Show mask", true);
        let hide = overlay("mask-hide", "Hide mask", false);
        let invert = radix::Toggle::new("mask-invert")
            .look(look)
            .size(radix::ButtonSize::One)
            .accent()
            .label("Invert")
            .on_value_changed(cx, |this: &mut Workspace, inverted, cx| {
                this.viewport.update(cx, |v, cx| {
                    if let Some(mut mask) = v.adjustments().gradient_mask {
                        mask.inverted = inverted;
                        v.set_gradient_mask(Some(mask), cx);
                    }
                });
            })
            .spawn(cx);
        let remove = text_button("mask-remove", "Remove", look)
            .size(radix::ButtonSize::One)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| v.set_gradient_mask(None, cx));
            })
            .spawn(cx);
        let mut slider = |id, range, initial, edit: fn(&mut GradientMask, f32)| {
            radix::Slider::new(id)
                .look(look)
                .range(range)
                .step(1.)
                .value(initial)
                .on_event(cx, move |this: &mut Workspace, event, cx| {
                    this.slider_event(
                        super::Tool::MaskSlider,
                        event,
                        |v, value| {
                            let mut mask = v.adjustments().gradient_mask?;
                            edit(&mut mask, value);
                            Some(super::Update::Mask(mask))
                        },
                        cx,
                    );
                })
                .spawn(cx)
        };
        let exposure = slider("mask-exposure", -50.0..50.0, 0., |m, v| m.exposure = v / 10.);
        let rotation = slider("mask-rotation", -180.0..180.0, 0., |m, v| {
            if let Shape::Radial(e) = &mut m.shape {
                e.angle = v;
            }
        });
        let feather = slider("mask-feather", 0.0..100.0, 50., |m, v| {
            if let Shape::Radial(e) = &mut m.shape {
                e.feather = v / 100.;
            }
        });
        Self { linear, radial, edit, done, show, hide, invert, remove, exposure, rotation, feather }
    }

    pub fn sync(&self, enabled: bool, mask: Option<GradientMask>, cx: &mut App) {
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

    pub fn view(&self, chrome: &LumaChrome, v: &Viewport) -> impl IntoElement + use<> {
        let body = div().flex().flex_col().gap(px(4.)).text_size(px(12.)).text_color(chrome.body_text);
        if !v.has_image() {
            return body.text_color(chrome.muted_text).child("Open a photo to add a mask.");
        }
        let Some(mask) = v.adjustments().gradient_mask else {
            return body.child(self.linear.clone()).child(self.radial.clone());
        };
        let editing = v.targets_gradient();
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
        body.child(div().flex().items_center().justify_between().child(title).child(if editing {
            self.done.clone()
        } else {
            self.edit.clone()
        }))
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
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(if v.gradient_overlay_visible() {
                    self.hide.clone()
                } else {
                    self.show.clone()
                })
                .child(div().debug_selector(|| "mask-invert".into()).child(self.invert.clone()))
                .child(self.remove.clone()),
        )
        .when(editing, |body| {
            body.child(div().text_color(chrome.muted_text).child(match mask.shape {
                Shape::Linear { .. } => "Drag to draw, or move either handle.",
                Shape::Radial(_) => "Drag outward to draw an ellipse.",
            }))
        })
    }
}
