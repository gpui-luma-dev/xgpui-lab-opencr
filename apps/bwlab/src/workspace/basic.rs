//! Brightness and contrast controls share the viewport's display curve with the Levels editor.
use gpui::{App, Context, Entity, div, prelude::*, px};
use lucide_svg_static::Icon;
use opencr_core::{
    editor::{Edit, Field, Tool, Update},
    engine::levels::BasicAdjustments,
    tools::ButtonFlag,
};
use xgpui_luma::{
    controls::{button::Button, slider::Slider},
    infra::icon::lucide_icon,
    prelude::HasPresenter,
    theme::LumaChrome,
};
use xgpui_luma_look_radix::{self as radix, Look};
use super::{Workspace, controls::icon_button};

type Row = (&'static str, &'static str, Field);

struct Group {
    title: &'static str,
    toggle: &'static str,
    reset: &'static str,
    reset_edit: Edit,
    rows: &'static [Row],
}

const GROUPS: [Group; 2] = [
    Group {
        title: "Brightness Adjustments",
        toggle: "basic-toggle",
        reset: "basic-reset",
        reset_edit: Edit::ResetBrightness,
        rows: &[
            ("basic-brightness", "Brightness", Field::Brightness),
            ("basic-whites", "Whites", Field::Whites),
            ("basic-highlights", "Highlights", Field::Highlights),
            ("basic-midtones", "Midtones", Field::Midtones),
            ("basic-shadows", "Shadows", Field::Shadows),
            ("basic-blacks", "Blacks", Field::Blacks),
        ],
    },
    Group {
        title: "Contrast Adjustments",
        toggle: "contrast-toggle",
        reset: "contrast-reset",
        reset_edit: Edit::ResetContrast,
        rows: &[
            ("contrast", "Contrast", Field::Contrast),
            ("soft-contrast", "Soft Contrast", Field::Soft),
            ("hard-contrast", "Hard Contrast", Field::Hard),
            ("amplify-whites", "Amplify Whites", Field::AmplifyWhites),
            ("amplify-blacks", "Amplify Blacks", Field::AmplifyBlacks),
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

    pub fn sync(&self, enabled: bool, basic: BasicAdjustments, cx: &mut App) {
        for section in &self.sections {
            for ((_, _, field), slider) in section.rows.iter().zip(&section.sliders) {
                let value = field.value(basic);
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
        let Group { title, toggle, reset, reset_edit, rows } = GROUPS[index];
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
                this.viewport.update(cx, |v, cx| v.edit_basic(reset_edit, cx));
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
                    .on_event(cx, move |this: &mut Workspace, event, cx| {
                        this.slider_event(
                            Tool::Basic(field),
                            event,
                            |_, value| Some(Update::Value(value.round() as i8)),
                            cx,
                        );
                    })
                    .spawn(cx)
            })
            .collect();
        Self { header, collapsed, reset, rows, sliders }
    }

    fn view(&self, chrome: &LumaChrome, basic: BasicAdjustments) -> impl IntoElement {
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
                    let value = field.value(basic);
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
