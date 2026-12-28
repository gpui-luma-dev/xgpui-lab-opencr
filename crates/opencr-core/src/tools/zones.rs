//! Zone System reads the same displayed tones as Histogram. No photo access or counting here.
use std::sync::Arc;

use gpui::{
    Bounds, Context, Entity, Hsla, IntoElement, Pixels, Window, canvas, div, fill, hsla, point, prelude::*, px, size,
};
use crate::engine::histogram::{BINS, Histogram, Zones};
use crate::histogram_view::paint_channel;
use crate::theme::LookExt;
use xgpui_luma::controls::{button::Button, button_family::ButtonFamilyRole};
use xgpui_luma::prelude::HasPresenter;
use xgpui_luma_look_radix::{self as radix, Look, ScaleFamily};

use super::ButtonFlag;

const ZONES: usize = Zones::COUNT;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Channel {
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
    Mask,
    Zone(usize),
    Channel(Channel),
}

struct Control {
    choice: Choice,
    active: ButtonFlag,
    button: Entity<Button>,
}

/// Zone choices are independent of the current image. Observe this entity to
/// apply [Self::mask] when visible and clear the viewport mask when hidden.
pub struct ZoneSystem {
    selected: Zones,
    enabled: bool,
    channel: Channel,
    controls: Vec<Control>,
}

impl ZoneSystem {
    pub fn new(look: &Arc<Look>, cx: &mut Context<Self>) -> Self {
        let mut panel =
            Self { selected: Zones::default(), enabled: true, channel: Channel::Luma, controls: Vec::new() };
        for choice in std::iter::once(Choice::Mask)
            .chain((0..ZONES).map(Choice::Zone))
            .chain(Channel::ALL.into_iter().map(Choice::Channel))
        {
            let active = ButtonFlag::default();
            let button = button(choice, active.clone(), look)
                .on_activate(cx, move |panel: &mut Self, cx| {
                    match choice {
                        Choice::Mask => panel.enabled = !panel.enabled,
                        Choice::Zone(i) => panel.selected.toggle(i),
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

    pub fn channel(&self) -> Channel {
        self.channel
    }

    pub fn selected(&self) -> Zones {
        self.selected
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Disabling the overlay preserves the user's zone selection.
    pub fn mask(&self) -> Zones {
        if self.enabled { self.selected } else { Zones::default() }
    }

    fn sync(&self, cx: &mut Context<Self>) {
        for control in &self.controls {
            let selected = match control.choice {
                Choice::Mask => self.enabled,
                Choice::Zone(i) => self.selected.contains(i),
                Choice::Channel(i) => self.channel == i,
            };
            control.active.set(selected, &control.button, cx);
        }
    }

    pub fn view(&self, look: &Look, counts: Option<Arc<Histogram>>) -> impl IntoElement {
        let chrome = look.chrome();
        let channel = self.channel;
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
                                let plot = Plot { channel, counts: counts.as_deref(), ink: chrome.body_text };
                                plot.paint(bounds, window);
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(div().flex().flex_none().justify_center().gap(px(7.0)).children(row(true)))
    }
}

fn button(choice: Choice, active: ButtonFlag, look: &Arc<Look>) -> radix::Button {
    let (id, label, side) = match choice {
        Choice::Mask => ("zone-all".to_string(), "✓", 17.0),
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
            let text = match choice {
                Choice::Mask if !selected => String::new(),
                Choice::Zone(i) if selected => i.to_string(),
                _ => label.to_owned(),
            };
            div()
                .text_size(px(if label == "RGB" || label.is_empty() { 10.0 } else { 15.0 }))
                .text_color(if matches!(choice, Choice::Zone(_)) {
                    gpui::rgb(0xff1616).into()
                } else if selected && matches!(choice, Choice::Channel(_)) {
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
                Choice::Mask => root,
                Choice::Zone(i) => root
                    .bg(hsla(0.0, 0.0, i as f32 / (ZONES - 1) as f32, 1.0))
                    .when(selected, |root| root.border_2().border_color(gpui::rgb(0xff1616))),
                Choice::Channel(_) => {
                    root.rounded_full().border_2().when(selected, |root| root.bg(accent).border_color(accent))
                }
            }
        })
}

struct Plot<'a> {
    channel: Channel,
    counts: Option<&'a Histogram>,
    ink: Hsla,
}

impl Plot<'_> {
    fn paint(self, bounds: Bounds<Pixels>, window: &mut Window) {
        let Self { channel, counts, ink } = self;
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
    }
}

// The active channels share a scale. Ignore clipped endpoints when scaling the interior.
fn paint_counts(counts: &Histogram, channel: Channel, bounds: Bounds<Pixels>, ink: Hsla, window: &mut Window) {
    let indices = channel.indices();
    let peak = counts.peak_for(indices);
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
