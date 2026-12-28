//! Brightness controls share the viewport's display curve with the Levels editor.
use gpui::{App, Context, Entity, div, prelude::*, px};
use lucide_svg_static::Icon;
use opencr_core::{engine::levels::BasicAdjustments, tools::ButtonFlag};
use xgpui_luma::{
    controls::{button::Button, slider::Slider},
    infra::icon::lucide_icon,
    prelude::HasPresenter,
    theme::LumaChrome,
};
use xgpui_luma_look_radix::{self as radix, Look};
use super::{Workspace, controls::icon_button};

const ROWS: [(&str, &str); 6] = [
    ("basic-brightness", "Brightness"),
    ("basic-whites", "Whites"),
    ("basic-highlights", "Highlights"),
    ("basic-midtones", "Midtones"),
    ("basic-shadows", "Shadows"),
    ("basic-blacks", "Blacks"),
];

fn values(basic: BasicAdjustments) -> [i8; 6] {
    [basic.brightness, basic.whites, basic.highlights, basic.midtones, basic.shadows, basic.blacks]
}

pub(super) struct Basic {
    header: Entity<Button>,
    collapsed: ButtonFlag,
    reset: Entity<Button>,
    sliders: [Slider; 6],
}

impl Basic {
    pub fn new(look: &Look, cx: &mut Context<Workspace>) -> Self {
        let collapsed = ButtonFlag::default();
        let arrow = collapsed.clone();
        let header = radix::Button::new("basic-toggle")
            .look(look)
            .content_only()
            .content(move |model, _| {
                let icon = if arrow.get() {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(lucide_icon(icon, model.foreground(), model.icon_size()))
                    .child("Brightness Adjustments")
            })
            .with_template_modifier(|root, _| root.debug_selector(|| "basic-toggle".into()))
            .on_activate(cx, |this: &mut Workspace, cx| {
                let basic = &this.basic;
                basic.collapsed.set(!basic.collapsed.get(), &basic.header, cx);
                cx.notify();
            })
            .spawn(cx);
        let reset = icon_button("basic-reset", Icon::RotateCcw, look)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| v.set_levels(v.levels().with_basic(Default::default()), cx));
            })
            .spawn(cx);
        let sliders = std::array::from_fn(|i| {
            radix::Slider::new(ROWS[i].0)
                .look(look)
                .range(-100.0..100.0)
                .step(1.)
                .value(0.)
                .enabled(false)
                .on_value_changed(cx, move |this: &mut Workspace, _, value, cx| {
                    this.viewport.update(cx, |v, cx| {
                        let levels = v.levels();
                        let mut next = values(levels.basic());
                        next[i] = value.round() as i8;
                        let [brightness, whites, highlights, midtones, shadows, blacks] = next;
                        v.set_levels(
                            levels.with_basic(BasicAdjustments {
                                brightness,
                                whites,
                                highlights,
                                midtones,
                                shadows,
                                blacks,
                            }),
                            cx,
                        );
                    });
                })
                .spawn(cx)
        });
        Self { header, collapsed, reset, sliders }
    }

    pub fn sync(&self, enabled: bool, basic: BasicAdjustments, cx: &mut App) {
        for (slider, value) in self.sliders.iter().zip(values(basic)) {
            slider.update(cx, |slider, cx| {
                slider.set_enabled(enabled, cx);
                if slider.value() != f32::from(value) {
                    slider.set_value(value, cx);
                }
            });
        }
    }

    pub fn view(&self, chrome: &LumaChrome, basic: BasicAdjustments) -> impl IntoElement {
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(28.))
            .child(self.header.clone())
            .child(self.reset.clone());
        div().flex().flex_col().text_size(px(12.)).text_color(chrome.body_text).child(header).when(
            !self.collapsed.get(),
            |body| {
                body.children(ROWS.into_iter().zip(values(basic)).zip(&self.sliders).map(
                    |(((id, label), value), slider)| {
                        div()
                            .flex()
                            .items_center()
                            .h(px(25.))
                            .gap(px(8.))
                            .child(div().w(px(68.)).text_right().child(label))
                            .child(div().debug_selector(move || id.into()).flex_1().min_w_0().child(slider.clone()))
                            .child(div().w(px(42.)).text_right().child(format!("{value}%")))
                    },
                ))
            },
        )
    }
}
