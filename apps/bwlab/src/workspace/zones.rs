//! Zone System reads the same displayed tones as Histogram. No photo access or counting here.
use std::sync::Arc;

use gpui::{
    Bounds, Context, Entity, Hsla, IntoElement, Pixels, Window, canvas, div, fill, hsla, point, prelude::*, px, size,
};
use opencr_core::engine::histogram::{BINS, Histogram};
use opencr_core::histogram_view::paint_channel;
use opencr_core::theme::LookExt;
use xgpui_luma::controls::{button::Button, button_family::ButtonFamilyRole};
use xgpui_luma::prelude::HasPresenter;
use xgpui_luma_look_radix::{self as radix, Look, ScaleFamily};

use super::{Workspace, controls::Flag};

const ZONES: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Channel {
    Rgb,
    Red,
    Green,
    Blue,
    Luma,
}

impl Channel {
    const ALL: [Self; 5] = [Self::Rgb, Self::Red, Self::Green, Self::Blue, Self::Luma];

    fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Red => "R",
            Self::Green => "G",
            Self::Blue => "B",
            Self::Luma => "L",
        }
    }

    fn indices(self) -> &'static [usize] {
        match self {
            Self::Rgb => &[0, 1, 2],
            Self::Red => &[0],
            Self::Green => &[1],
            Self::Blue => &[2],
            Self::Luma => &[3],
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    All,
    Zone(usize),
    Channel(Channel),
}

struct Control {
    choice: Choice,
    active: Flag,
    button: Entity<Button>,
}

pub(super) struct ZoneSystem {
    pub(super) zone: Option<usize>,
    pub(super) channel: Channel,
    controls: Vec<Control>,
}

impl ZoneSystem {
    pub fn new(look: &Arc<Look>, cx: &mut Context<Workspace>) -> Self {
        let mut panel = Self { zone: None, channel: Channel::Luma, controls: Vec::new() };
        for choice in std::iter::once(Choice::All)
            .chain((0..ZONES).map(Choice::Zone))
            .chain(Channel::ALL.into_iter().map(Choice::Channel))
        {
            let active = Flag::default();
            let button = button(choice, active.clone(), look)
                .on_activate(cx, move |workspace: &mut Workspace, cx| {
                    let panel = &mut workspace.zones;
                    match choice {
                        Choice::All => panel.zone = None,
                        Choice::Zone(i) => panel.zone = (panel.zone != Some(i)).then_some(i),
                        Choice::Channel(i) => panel.channel = i,
                    }
                    panel.sync(cx);
                    cx.notify();
                })
                .spawn(cx);
            panel.controls.push(Control { choice, active, button });
        }
        panel.sync(cx);
        panel
    }

    fn sync(&self, cx: &mut Context<Workspace>) {
        for control in &self.controls {
            let selected = match control.choice {
                Choice::All => self.zone.is_none(),
                Choice::Zone(i) => self.zone == Some(i),
                Choice::Channel(i) => self.channel == i,
            };
            control.active.set(selected, &control.button, cx);
        }
    }

    pub fn view(&self, look: &Look, counts: Option<Arc<Histogram>>) -> impl IntoElement {
        let chrome = look.chrome();
        let accent = look.resolve_step(ScaleFamily::Color, 9).hsla();
        let channel = self.channel;
        let zone = self.zone;
        let row = |channels| {
            self.controls
                .iter()
                .filter(move |control| matches!(control.choice, Choice::Channel(_)) == channels)
                .map(|control| control.button.clone())
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(7.0))
            .child(div().flex().flex_none().justify_between().children(row(false)))
            .child(
                div()
                    .debug_selector(|| "zone-plot".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .bg(chrome.content_background)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let plot =
                                    Plot { channel, zone, counts: counts.as_deref(), ink: chrome.body_text, accent };
                                plot.paint(bounds, window);
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(div().flex().flex_none().justify_center().gap(px(7.0)).children(row(true)))
    }
}

fn button(choice: Choice, active: Flag, look: &Arc<Look>) -> radix::Button {
    let (id, label, side) = match choice {
        Choice::All => ("zone-all".to_string(), "✓", 17.0),
        Choice::Zone(i) => (format!("zone-{i}"), "", 17.0),
        Choice::Channel(i) => (format!("zone-{}", i.label()), i.label(), 31.0),
    };
    let look = look.clone();
    let checked = active.clone();
    radix::Button::new(id.clone())
        .look(&look)
        .content_only()
        .role(ButtonFamilyRole::Icon)
        .face_height(side)
        .content(move |model, _| {
            let selected = checked.get();
            let text = if choice == Choice::All && !selected { "" } else { label };
            div()
                .text_size(px(if label == "RGB" { 10.0 } else { 15.0 }))
                .text_color(if selected && matches!(choice, Choice::Channel(_)) {
                    gpui::white()
                } else {
                    model.foreground()
                })
                .font_weight(gpui::FontWeight::BOLD)
                .child(text)
        })
        .with_template_modifier(move |root, _| {
            let chrome = look.chrome();
            let accent = look.resolve_step(ScaleFamily::Color, 9).hsla();
            let id = id.clone();
            let selected = active.get();
            let root = root
                .debug_selector(move || id.clone())
                .size(px(side))
                .p_0()
                .rounded(px(4.0))
                .border_1()
                .border_color(chrome.body_text.opacity(0.22));
            match choice {
                Choice::All => root,
                Choice::Zone(i) => root
                    .bg(hsla(0.0, 0.0, i as f32 / (ZONES - 1) as f32, 1.0))
                    .when(selected, |root| root.border_2().border_color(accent)),
                Choice::Channel(_) => {
                    root.rounded_full().border_2().when(selected, |root| root.bg(accent).border_color(accent))
                }
            }
        })
}

struct Plot<'a> {
    channel: Channel,
    zone: Option<usize>,
    counts: Option<&'a Histogram>,
    ink: Hsla,
    accent: Hsla,
}

impl Plot<'_> {
    fn paint(self, bounds: Bounds<Pixels>, window: &mut Window) {
        let Self { channel, zone, counts, ink, accent } = self;
        let line = ink.opacity(0.07);
        let width = bounds.size.width / ZONES as f32;
        for i in 1..ZONES {
            let start = point(bounds.left() + width * i as f32, bounds.top());
            window.paint_quad(fill(Bounds::new(start, size(px(1.0), bounds.size.height)), line));
        }
        for i in 1..4 {
            let start = point(bounds.left(), bounds.top() + bounds.size.height * (i as f32 / 4.0));
            window.paint_quad(fill(Bounds::new(start, size(bounds.size.width, px(1.0))), line));
        }
        if let Some(counts) = counts {
            paint_counts(counts, channel, bounds, ink, window);
        }
        if let Some(i) = zone {
            let start = point(bounds.left() + width * i as f32, bounds.top());
            window.paint_quad(fill(Bounds::new(start, size(width, bounds.size.height)), accent.opacity(0.36)));
        }
    }
}

// The active channels share a scale. Ignore clipped endpoints when scaling the interior.
fn paint_counts(counts: &Histogram, channel: Channel, bounds: Bounds<Pixels>, ink: Hsla, window: &mut Window) {
    let indices = channel.indices();
    let peak = indices.iter().flat_map(|&i| &counts.channels[i][1..BINS - 1]).copied().max().unwrap_or(1);
    for &i in indices {
        let color = if i == 3 {
            ink.opacity(0.86)
        } else {
            hsla([0.0, 0.36, 0.62][i], 0.8, 0.55, if channel == Channel::Rgb { 0.48 } else { 0.84 })
        };
        paint_channel(&counts.channels[i], peak, bounds, color, false, window);
    }
    for (bin, x) in [(0, bounds.left()), (BINS - 1, bounds.right() - px(10.0))] {
        let clipped = indices.iter().any(|&i| counts.channels[i][bin] > 0);
        let rect = Bounds::new(point(x, bounds.top()), size(px(10.0), px(10.0)));
        window.paint_quad(gpui::quad(
            rect,
            px(0.0),
            ink.opacity(if clipped { 0.85 } else { 0.0 }),
            px(1.0),
            ink.opacity(0.25),
            gpui::BorderStyle::Solid,
        ));
    }
}
