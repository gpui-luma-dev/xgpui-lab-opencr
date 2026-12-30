//! The Luma buttons and menus, created once and placed by the views.
use std::collections::HashMap;
use std::sync::Arc;
use opencr_core::editor::{Edit, LevelEdit};
use opencr_core::tools::ButtonFlag as Flag;

use gpui::{Context, Entity, SharedString, div, prelude::*, px};
use lucide_svg_static::Icon;
use xgpui_luma::controls::button::Button;
use xgpui_luma::controls::button_family::ButtonFamilyRole;
use xgpui_luma::controls::popup_menu::PopupMenu;
use xgpui_luma::infra::icon::lucide_icon;
use xgpui_luma::infra::menu_item::MenuItem;
use xgpui_luma::prelude::HasPresenter;
use xgpui_luma_look_radix::{self as radix, ButtonSize, Look};

use super::move_handle::{Movable, move_handle};
use super::toolbar::{self, BUTTON};
use super::Workspace;
use crate::layout::{Layout, PanelId};

/// The toolbar's tools, in order.
const TOOLS: [(&str, Icon); 6] = [
    ("tool-pan", Icon::Hand),
    ("tool-compare", Icon::Columns2),
    ("tool-zones", Icon::Target),
    ("tool-mask", Icon::Contrast),
    ("tool-brush", Icon::Brush),
    ("tool-crop", Icon::Crop),
];

pub(super) const TOOL_COUNT: usize = TOOLS.len();

/// The buttons in one panel's header.
pub(super) struct PanelControls {
    pub grip: Entity<Button>,
    pub menu: Entity<PopupMenu>,
    pub pin: Entity<Button>,
    /// Draws the pin in the accent color.
    pub pinned: Flag,
    pub collapse: Entity<Button>,
    /// Turns the collapse arrow.
    pub collapsed: Flag,
    pub close: Entity<Button>,
}

pub(super) struct Controls {
    panels: HashMap<PanelId, PanelControls>,
    /// Shows and hides panels, from the top bar.
    pub panels_menu: Entity<PopupMenu>,
    history: [Entity<Button>; 2],
    /// The top bar's buttons, left to right.
    pub top_bar: Vec<Entity<Button>>,
    pub toolbar_grip: Entity<Button>,
    /// Pinning everything holds the toolbar too.
    pub toolbar_held: Flag,
    pub tools: Vec<Entity<Button>>,
    pub presets: Entity<Button>,
    /// Turns the presets button's chevron.
    pub presets_open: Flag,
    pub reset_levels: Entity<Button>,
    pub close_presets: Entity<Button>,
}

impl Controls {
    pub fn new(look: &Arc<Look>, layout: &Layout, cx: &mut Context<Workspace>) -> Self {
        let panels = layout.ids().map(|id| (id, panel_controls(id, look, cx))).collect();
        let panels_menu = radix::PopupMenu::new("panels")
            .look(look)
            .gray()
            .size(ButtonSize::Two)
            .label("Panels")
            .with_template_modifier(|root, _| root.debug_selector(|| "panels".into()))
            .items(panels_items(layout))
            .on_select(cx, |this: &mut Workspace, item, _, cx| this.panels_command(item.as_ref(), cx))
            .spawn(cx);

        let open = text_button("open", "Open", look)
            .on_activate(cx, |this: &mut Workspace, cx| this.open_file(cx))
            .spawn(cx);
        let theme = icon_button("theme", Icon::SunMoon, look)
            .on_activate(cx, |this: &mut Workspace, cx| this.toggle_theme(cx))
            .spawn(cx);
        let history = [("undo", "Undo", super::Direction::Undo), ("redo", "Redo", super::Direction::Redo)].map(
            |(id, label, direction)| {
                text_button(id, label, look)
                    .enabled(false)
                    .on_activate(cx, move |this: &mut Workspace, cx| this.history(direction, cx))
                    .spawn(cx)
            },
        );
        let mut disabled = |id, label| text_button(id, label, look).enabled(false).spawn(cx);
        let top_bar = vec![
            disabled("zoom", "Fit"),
            open,
            history[0].clone(),
            history[1].clone(),
            disabled("export", "Export"),
            theme,
        ];

        let toolbar_held = Flag::default();
        let toolbar_grip = move_handle("toolbar-grip", Movable::Toolbar, toolbar::GRIP, toolbar_held.clone(), look, cx);
        let tools = TOOLS
            .into_iter()
            .enumerate()
            .map(|(index, (id, icon))| {
                let button = icon_button(id, icon, look);
                if id == "tool-mask" {
                    return button
                        .on_activate(cx, |this: &mut Workspace, cx| {
                            this.change(cx, |layout| {
                                layout.set_hidden(PanelId::Masks, false);
                                if layout.panel(PanelId::Masks).collapsed {
                                    layout.toggle_collapsed(PanelId::Masks);
                                }
                            });
                            for host in &this.hosts {
                                host.reveal(PanelId::Masks, cx);
                            }
                            this.sync_panels_menu(cx);
                        })
                        .spawn(cx);
                }
                if id != "tool-compare" {
                    return button.enabled(id != "tool-pan").spawn(cx);
                }
                let active = Flag::default();
                let selected = active.clone();
                let colors = look.clone();
                button
                    .content(move |model, _| {
                        let color = if selected.get() {
                            colors.resolve_step(radix::ScaleFamily::Color, 11).hsla()
                        } else {
                            model.foreground()
                        };
                        lucide_icon(icon, color, model.icon_size())
                    })
                    .on_activate(cx, move |this: &mut Workspace, cx| {
                        use xgpui_luma::controls::dock_splitter::SplitterOrientation;
                        let comparing =
                            this.viewport.update(cx, |view, cx| view.toggle_compare(SplitterOrientation::Vertical, cx));
                        active.set(comparing, &this.controls.tools[index], cx);
                    })
                    .spawn(cx)
            })
            .collect();

        let presets_open = Flag::default();
        let chevron = presets_open.clone();
        let presets = text_button("tray", "Presets", look)
            .content(move |model, _| {
                let icon = if chevron.get() {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronUp
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(lucide_icon(icon, model.foreground(), model.icon_size()))
                    .child("Presets")
            })
            .on_activate(cx, |this: &mut Workspace, cx| this.toggle_tray(cx))
            .spawn(cx);
        let close_presets = icon_button("tray-close", Icon::X, look)
            .on_activate(cx, |this: &mut Workspace, cx| this.toggle_tray(cx))
            .spawn(cx);

        let reset_levels = icon_button("levels-reset", Icon::RotateCcw, look)
            .on_activate(cx, |this: &mut Workspace, cx| {
                this.viewport.update(cx, |v, cx| v.apply_edit(Edit::Levels(LevelEdit::Reset), cx));
            })
            .spawn(cx);
        Self {
            history,
            reset_levels,
            panels,
            panels_menu,
            top_bar,
            toolbar_grip,
            toolbar_held,
            tools,
            presets,
            presets_open,
            close_presets,
        }
    }

    pub fn sync_history(&self, state: opencr_core::editor::Snapshot, cx: &mut gpui::App) {
        for (button, direction) in self.history.iter().zip([super::Direction::Undo, super::Direction::Redo]) {
            button.update(cx, |b, cx| b.set_enabled(state.history(direction, state.revision).is_ok(), cx));
        }
    }

    pub fn add_panel(&mut self, id: PanelId, look: &Arc<Look>, cx: &mut Context<Workspace>) {
        self.panels.insert(id, panel_controls(id, look, cx));
    }

    pub fn retain_built_ins(&mut self) {
        self.panels.retain(|id, _| !matches!(id, PanelId::Blank(_)));
    }

    pub fn panel(&self, id: PanelId) -> &PanelControls {
        &self.panels[&id]
    }
}

fn panel_controls(id: PanelId, look: &Arc<Look>, cx: &mut Context<Workspace>) -> PanelControls {
    let name = |part: &str| SharedString::from(format!("{}-{part}", id.key()));
    let menu = radix::PopupMenu::new(name("menu"))
        .look(look)
        .gray()
        .size(ButtonSize::One)
        .icon(Icon::PanelLeft)
        .aria_label("Dock or float")
        .items([
            MenuItem::new("left").label("Dock left"),
            MenuItem::new("float").label("Float"),
            MenuItem::new("right").label("Dock right"),
            MenuItem::separator("separator"),
            MenuItem::new("reset").label("Reset position"),
        ])
        .on_select(cx, move |this: &mut Workspace, item, _, cx| this.panel_command(id, item.as_ref(), cx))
        .spawn(cx);
    let pinned = Flag::default();
    let grip = move_handle(name("grip"), Movable::Panel(id), BUTTON, pinned.clone(), look, cx);
    let pin = icon_button(name("pin"), Icon::Pin, look)
        .content({
            let pinned = pinned.clone();
            let look = look.clone();
            move |model, _| {
                let color = if pinned.get() {
                    look.resolve_step(radix::ScaleFamily::Color, 11).hsla()
                } else {
                    model.foreground()
                };
                lucide_icon(Icon::Pin, color, model.icon_size())
            }
        })
        .on_activate(cx, move |this: &mut Workspace, cx| this.change(cx, |layout| layout.toggle_pinned(id)))
        .spawn(cx);
    let collapsed = Flag::default();
    let collapse = icon_button(name("collapse"), Icon::ChevronDown, look)
        .content({
            let collapsed = collapsed.clone();
            move |model, _| {
                let (icon, state) = if collapsed.get() {
                    (Icon::ChevronRight, "collapsed")
                } else {
                    (Icon::ChevronDown, "expanded")
                };
                div().debug_selector(move || format!("{}-{state}", id.key())).child(lucide_icon(
                    icon,
                    model.foreground(),
                    model.icon_size(),
                ))
            }
        })
        .on_activate(cx, move |this: &mut Workspace, cx| this.change(cx, |layout| layout.toggle_collapsed(id)))
        .spawn(cx);
    let close = icon_button(name("close"), Icon::X, look)
        .on_activate(cx, move |this: &mut Workspace, cx| this.close_panel(id, cx))
        .spawn(cx);
    PanelControls { grip, menu, pin, pinned, collapse, collapsed, close }
}

/// The Panels menu, which ticks the panels that show.
pub(super) fn panels_items(layout: &Layout) -> Vec<MenuItem> {
    let mut items = vec![MenuItem::new("new-panel").label("New Panel"), MenuItem::separator("new-separator")];
    items.extend(layout.ids().map(|id| {
        let tick = if layout.panel(id).hidden { "   " } else { "✓ " };
        MenuItem::new(id.key()).label(format!("{tick}{}", id.title()))
    }));
    items.push(MenuItem::separator("separator"));
    items.push(MenuItem::new("pin-all").label(if layout.all_pinned() { "Unpin all" } else { "Pin all" }));
    items.push(MenuItem::new("reset-layout").label("Reset layout"));
    items
}

/// A square button showing one icon. Its id is also its test selector.
pub(super) fn icon_button(id: impl Into<SharedString>, icon: Icon, look: &Look) -> radix::Button {
    let id: SharedString = id.into();
    radix::Button::new(id.clone())
        .role(ButtonFamilyRole::Icon)
        .content(move |model, _| lucide_icon(icon, model.foreground(), model.icon_size()))
        .look(look)
        .content_only()
        .size(ButtonSize::One)
        .with_template_modifier(move |root, _| {
            let id = id.clone();
            root.debug_selector(move || id.to_string())
        })
}

pub(super) fn text_button(id: &'static str, label: &'static str, look: &Look) -> radix::Button {
    radix::Button::new(id)
        .look(look)
        .outline()
        .gray()
        .size(ButtonSize::Two)
        .label(label)
        .with_template_modifier(move |root, _| root.debug_selector(move || id.into()))
}
