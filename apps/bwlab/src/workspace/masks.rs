//! One local adjustment. The viewport owns both the edit and its on-photo handles.
use gpui::{App, Context, Entity, div, prelude::*, px};
use opencr_core::{engine::gradient::LinearMask, viewport::Viewport};
use xgpui_luma::{
    controls::{button::Button, slider::Slider},
    theme::LumaChrome,
};
use xgpui_luma_look_radix::{self as radix, Look};
use super::{Workspace, controls::text_button};

pub(super) struct Masks {
    add: Entity<Button>,
    edit: Entity<Button>,
    done: Entity<Button>,
    show: Entity<Button>,
    hide: Entity<Button>,
    invert: Entity<Button>,
    remove: Entity<Button>,
    exposure: Slider,
}

impl Masks {
    pub fn new(look: &Look, cx: &mut Context<Workspace>) -> Self {
        let add = text_button("mask-add", "Add linear gradient", look)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| {
                    v.set_linear_mask(Some(LinearMask::default()), cx);
                    v.edit_gradient(true, cx);
                })
            })
            .spawn(cx);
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
        let invert = text_button("mask-invert", "Invert", look)
            .size(radix::ButtonSize::One)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| {
                    if let Some(mut mask) = v.adjustments().linear_mask {
                        std::mem::swap(&mut mask.full, &mut mask.clear);
                        v.set_linear_mask(Some(mask), cx);
                    }
                });
            })
            .spawn(cx);
        let remove = text_button("mask-remove", "Remove", look)
            .size(radix::ButtonSize::One)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| v.set_linear_mask(None, cx));
            })
            .spawn(cx);
        let exposure = radix::Slider::new("mask-exposure")
            .look(look)
            .range(-50.0..50.0)
            .step(1.)
            .value(0.)
            .on_value_changed(cx, |this: &mut Workspace, _, value, cx| {
                this.viewport.update(cx, |v, cx| {
                    if let Some(mut mask) = v.adjustments().linear_mask {
                        mask.exposure = value / 10.;
                        v.set_linear_mask(Some(mask), cx);
                    }
                });
            })
            .spawn(cx);
        Self { add, edit, done, show, hide, invert, remove, exposure }
    }

    pub fn sync(&self, mask: Option<LinearMask>, cx: &mut App) {
        let value = mask.map_or(0., |m| (m.exposure * 10.).round());
        self.exposure.update(cx, |s, cx| {
            if s.value() != value {
                s.set_value(value, cx);
            }
        });
    }

    pub fn view(&self, chrome: &LumaChrome, v: &Viewport) -> impl IntoElement + use<> {
        let body = div().flex().flex_col().gap(px(10.)).text_size(px(12.)).text_color(chrome.body_text);
        if !v.has_image() {
            return body.text_color(chrome.muted_text).child("Open a photo to add a mask.");
        }
        let Some(mask) = v.adjustments().linear_mask else {
            return body.child(self.add.clone());
        };
        let editing = v.editing_gradient();
        body.child(div().flex().items_center().justify_between().child("Linear gradient").child(if editing {
            self.done.clone()
        } else {
            self.edit.clone()
        }))
        .child(div().flex().justify_between().child("Exposure").child(format!("{:+.1} EV", mask.exposure)))
        .child(div().debug_selector(|| "mask-exposure".into()).child(self.exposure.clone()))
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(if v.gradient_overlay_visible() {
                    self.hide.clone()
                } else {
                    self.show.clone()
                })
                .child(self.invert.clone())
                .child(self.remove.clone()),
        )
        .when(editing, |body| {
            body.child(div().text_color(chrome.muted_text).child("Drag to draw, or move either handle."))
        })
    }
}
