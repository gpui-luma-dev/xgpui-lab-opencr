//! Brightness and contrast controls share the viewport's display curve with the Levels editor.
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

type Row = (&'static str, &'static str, fn(&mut BasicAdjustments) -> &mut i8);

struct Group {
    title: &'static str,
    toggle: &'static str,
    reset: &'static str,
    rows: &'static [Row],
}

const GROUPS: [Group; 2] = [
    Group {
        title: "Brightness Adjustments",
        toggle: "basic-toggle",
        reset: "basic-reset",
        rows: &[
            ("basic-brightness", "Brightness", |b| &mut b.brightness),
            ("basic-whites", "Whites", |b| &mut b.whites),
            ("basic-highlights", "Highlights", |b| &mut b.highlights),
            ("basic-midtones", "Midtones", |b| &mut b.midtones),
            ("basic-shadows", "Shadows", |b| &mut b.shadows),
            ("basic-blacks", "Blacks", |b| &mut b.blacks),
        ],
    },
    Group {
        title: "Contrast Adjustments",
        toggle: "contrast-toggle",
        reset: "contrast-reset",
        rows: &[
            ("contrast", "Contrast", |b| &mut b.contrast.amount),
            ("soft-contrast", "Soft Contrast", |b| &mut b.contrast.soft),
            ("hard-contrast", "Hard Contrast", |b| &mut b.contrast.hard),
            ("amplify-whites", "Amplify Whites", |b| &mut b.contrast.amplify_whites),
            ("amplify-blacks", "Amplify Blacks", |b| &mut b.contrast.amplify_blacks),
        ],
    },
];

pub(super) struct Basic {
    sections: [Section; GROUPS.len()],
}

impl Basic {
    pub fn new(look: &Look, cx: &mut Context<Workspace>) -> Self {
        Self { sections: std::array::from_fn(|i| Section::new(i, look, cx)) }
    }

    pub fn sync(&self, enabled: bool, mut basic: BasicAdjustments, cx: &mut App) {
        for section in &self.sections {
            for ((_, _, field), slider) in section.rows.iter().zip(&section.sliders) {
                let value = *field(&mut basic);
                slider.update(cx, |slider, cx| {
                    slider.set_enabled(enabled, cx);
                    if slider.value() != f32::from(value) {
                        slider.set_value(value, cx);
                    }
                });
            }
        }
    }

    pub fn view(&self, chrome: &LumaChrome, basic: BasicAdjustments) -> impl IntoElement {
        div().flex().flex_col().gap(px(8.)).children(self.sections.iter().map(|s| s.view(chrome, basic)))
    }
}

struct Section {
    header: Entity<Button>,
    collapsed: ButtonFlag,
    reset: Entity<Button>,
    rows: &'static [Row],
    sliders: Vec<Slider>,
}

impl Section {
    fn new(index: usize, look: &Look, cx: &mut Context<Workspace>) -> Self {
        let Group { title, toggle, reset, rows } = GROUPS[index];
        let collapsed = ButtonFlag::default();
        let arrow = collapsed.clone();
        let header = radix::Button::new(toggle)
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
                    .child(title)
            })
            .with_template_modifier(move |root, _| root.debug_selector(move || toggle.into()))
            .on_activate(cx, move |this: &mut Workspace, cx| {
                let basic = &this.basic.sections[index];
                basic.collapsed.set(!basic.collapsed.get(), &basic.header, cx);
                cx.notify();
            })
            .spawn(cx);
        let reset = icon_button(reset, Icon::RotateCcw, look)
            .on_activate(cx, move |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| {
                    let mut basic = v.levels().basic();
                    for (_, _, field) in rows {
                        *field(&mut basic) = 0;
                    }
                    v.set_levels(v.levels().with_basic(basic), cx);
                });
            })
            .spawn(cx);
        let sliders = rows
            .iter()
            .map(|&(id, _, field)| {
                radix::Slider::new(id)
                    .look(look)
                    .range(-100.0..100.0)
                    .step(1.)
                    .value(0.)
                    .enabled(false)
                    .on_value_changed(cx, move |this: &mut Workspace, _, value, cx| {
                        this.viewport.update(cx, |v, cx| {
                            let levels = v.levels();
                            let mut basic = levels.basic();
                            *field(&mut basic) = value.round() as i8;
                            v.set_levels(levels.with_basic(basic), cx);
                        });
                    })
                    .spawn(cx)
            })
            .collect();
        Self { header, collapsed, reset, rows, sliders }
    }

    fn view(&self, chrome: &LumaChrome, mut basic: BasicAdjustments) -> impl IntoElement {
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
                body.children(self.rows.iter().zip(&self.sliders).map(|(&(id, label, field), slider)| {
                    let value = *field(&mut basic);
                    div()
                        .flex()
                        .items_center()
                        .h(px(25.))
                        .gap(px(8.))
                        .child(div().w(px(94.)).text_right().child(label))
                        .child(div().debug_selector(move || id.into()).flex_1().min_w_0().child(slider.clone()))
                        .child(div().w(px(42.)).text_right().child(format!("{value}%")))
                }))
            },
        )
    }
}
