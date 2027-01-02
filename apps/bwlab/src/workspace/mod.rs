//! The window: a top bar over the work area, where the photo sits between the panel columns, with
//! the toolbar and presets tray under it. Full screen shows the photo alone, on black.
mod basic;
mod masks;
mod controls;
mod hosts;
mod move_handle;
mod panel;
mod style;
#[cfg(test)]
mod tests;
mod toolbar;
mod tray;

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    App, Bounds, Context, Entity, FocusHandle, IntoElement, KeyBinding, Pixels, Point, Render, SharedString, Window,
    WindowBounds, WindowHandle, WindowOptions, actions, div, prelude::*, px, size,
};
use opencr_core::theme::LookExt;
use xgpui_luma::theme::LumaChrome;
use opencr_core::{
    editor::{Direction, Tool, TransactionId, Update},
    tools::{LevelsEditor, ZoneSystem},
    viewport::Viewport,
};
use xgpui_luma::focus::LumaFocusScopeExt;
use xgpui_luma::key_handling::ActivateControl;
use xgpui_luma::theme::{LumaThemeSyncExt, ThemeMode};
use xgpui_luma_look_radix::Look;

use self::controls::Controls;
use crate::layout::{FIT_BOTTOM, FIT_SIDE, FIT_TOP, Layout, PanelId, Side, TOP_BAR};

const WINDOW_SIZE: [f32; 2] = [1400.0, 900.0];
const MIN_WINDOW_SIZE: [f32; 2] = [900.0, 560.0];

fn fit_insets() -> gpui::Edges<Pixels> {
    gpui::Edges { left: px(FIT_SIDE), right: px(FIT_SIDE), top: px(FIT_TOP), bottom: px(FIT_BOTTOM) }
}

actions!(
    bwlab,
    [
        /// Hide or show the panels, toolbar and presets, as Lightroom's Shift+Tab does.
        ToggleSurround,
        /// Show the photo alone on the whole screen, as Lightroom's F does, or go back.
        ToggleFullScreen,
        /// Go back from full screen.
        ExitFullScreen,
        Undo,
        Redo
    ]
);

/// The workspace's own keys. Call after the SDK's focus keys: Shift+Tab takes over their move to the
/// previous control.
pub(crate) fn bind_keys(cx: &mut App) {
    // The context `luma_focus_scope` gives the workspace.
    let context = Some("LumaFocus");
    cx.bind_keys([
        KeyBinding::new("shift-tab", ToggleSurround, context),
        KeyBinding::new("f", ToggleFullScreen, context),
        KeyBinding::new("cmd-z", Undo, context),
        KeyBinding::new("cmd-shift-z", Redo, context),
        KeyBinding::new("escape", ExitFullScreen, context),
    ]);
}

pub(crate) fn open(cx: &mut App, path: Option<PathBuf>) -> anyhow::Result<WindowHandle<Workspace>> {
    open_with_masks(cx, path, masks::examples())
}

fn open_with_masks(
    cx: &mut App,
    path: Option<PathBuf>,
    initial: masks::Slots,
) -> anyhow::Result<WindowHandle<Workspace>> {
    let of = |[width, height]: [f32; 2]| size(px(width), px(height));
    let bounds = Bounds::centered(None, of(WINDOW_SIZE), cx);
    let window = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(of(MIN_WINDOW_SIZE)),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| Workspace::new(window, initial, cx)),
    )?;
    if let Some(path) = path {
        window.update(cx, |workspace, _, cx| workspace.open_path(path, cx))?;
    }
    cx.activate(true);
    Ok(window)
}

pub(crate) struct Workspace {
    look: Arc<Look>,
    focus_scope: FocusHandle,
    viewport: Entity<Viewport>,
    controls: Controls,
    zones: Entity<ZoneSystem>,
    levels: LevelsEditor,
    basic: basic::Basic,
    masks: masks::Masks,
    layout: Layout,
    hosts: [hosts::Host; 3],
    dragging_panel: Option<PanelId>,
    slider_drag: Option<TransactionId>,
    /// The work area under the top bar, as last drawn.
    area: [f32; 2],
    /// Where the last pressed panel header or toolbar grip was held.
    grab: Point<Pixels>,
    tray_open: bool,
    /// Only the top bar and the photo are shown.
    surround_hidden: bool,
    full_screen: Option<FullScreen>,
    /// Stand-ins until presets exist. The tray fits however many there are.
    presets: Vec<SharedString>,
    #[cfg(target_os = "macos")]
    native_mode: Option<ThemeMode>,
}

/// What to undo on the way out of full screen.
struct FullScreen {
    /// The window was made to cover the screen for this, so it goes back afterwards.
    entered_window: bool,
}

/// Cover the whole screen, or stop. On macOS this is the instant kind: the system's animated full
/// screen cross-fades the old layout over the new one, which jitters from an expanded window.
fn toggle_screen_cover(window: &mut Window) {
    if cfg!(target_os = "macos") {
        window.toggle_simple_fullscreen();
    } else {
        window.toggle_fullscreen();
    }
}

impl Workspace {
    fn new(window: &mut Window, initial: masks::Slots, cx: &mut Context<Self>) -> Self {
        let look = style::look(ThemeMode::Dark);
        let focus_scope = cx.focus_handle();
        window.focus(&focus_scope, cx);
        let _ = window.set_color_mode(gpui::WindowColorMode::WideGamutSdr);
        let viewport = cx.new(|_| {
            Viewport::new(look.clone())
                .with_initial_masks(initial)
                .with_locked_center()
                .with_jpeg_support()
                .with_monochrome_default()
                .with_clipping_warnings()
        });
        Viewport::observe_document(&viewport, window, cx);
        let document = viewport.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            document.update(cx, |v, cx| v.request_window_close(window, cx)).unwrap_or(true)
        });
        // The photo sits straight on the work surface: no surround, and no status badge floating on it.
        viewport.update(cx, |viewport, cx| {
            viewport.set_fit_insets(fit_insets(), cx);
            viewport.set_clear_surround(true, cx);
            viewport.set_show_status(false, cx);
        });
        cx.observe(&viewport, |this, viewport, cx| {
            let v = viewport.read(cx);
            let adjust = v.adjustments();
            let size = v.shown_size();
            let visible = v.gradient_overlay_visible();
            let basic = v.active_basic();
            let enabled = v.desktop_can_edit();
            let state = v.editor_snapshot();
            this.controls.sync_history(state, cx);
            this.basic.sync(enabled, basic, cx);
            this.masks.sync(enabled, adjust.gradient_layers, adjust.gradient_mask, size, visible, cx);
            cx.notify();
        })
        .detach();
        // Closing a panel or hiding the surround can take the focused control with it, and the
        // workspace's keys are only heard from inside its focus scope.
        cx.on_focus_lost(window, |this, window, cx| window.focus(&this.focus_scope, cx)).detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.cancel_edit(cx);
            }
        })
        .detach();
        let layout = Layout::default();
        let controls = Controls::new(&look, &layout, cx);
        let zones = cx.new(|cx| ZoneSystem::new(&look, cx));
        cx.observe(&zones, |this, _, cx| {
            this.sync_photo_panels(cx);
            cx.notify();
        })
        .detach();
        let mut masks = masks::Masks::new(&look, cx);
        let adjust = viewport.read(cx).adjustments();
        masks.sync(false, adjust.gradient_layers, adjust.gradient_mask, None, false, cx);
        let workspace = Self {
            masks,
            basic: basic::Basic::new(&look, cx),
            levels: LevelsEditor::new(&look, &viewport, cx),
            zones,
            look,
            focus_scope,
            viewport,
            controls,
            hosts: [Some(Side::Left), Some(Side::Right), None].map(|side| hosts::Host::new(side, &layout, cx)),
            dragging_panel: None,
            slider_drag: None,
            layout,
            area: [WINDOW_SIZE[0], WINDOW_SIZE[1] - TOP_BAR],
            grab: Point::default(),
            tray_open: false,
            surround_hidden: false,
            full_screen: None,
            presets: (1..=12).map(|number| format!("Preset {number}").into()).collect(),
            #[cfg(target_os = "macos")]
            native_mode: None,
        };
        workspace.sync_photo_panels(cx);
        workspace
    }

    fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.viewport.update(cx, |viewport, cx| viewport.open_path(path, cx));
    }

    fn open_file(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open DNG or JPEG".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.open_path(path, cx));
            }
        })
        .detach();
    }

    /// Change the layout and redraw what shows it.
    fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Layout)) {
        edit(&mut self.layout);
        self.sync_layout(cx);
    }

    fn sync_photo_panels(&self, cx: &mut Context<Self>) {
        let visible = |id| {
            let panel = self.layout.panel(id);
            !self.surround_hidden && self.full_screen.is_none() && !panel.hidden && !panel.collapsed
        };
        let zones = visible(PanelId::ZoneSystem);
        let mask = if zones {
            self.zones.read(cx).mask()
        } else {
            Default::default()
        };
        self.viewport.update(cx, |view, cx| {
            view.set_histogram_visible(zones || visible(PanelId::Histogram) || visible(PanelId::Levels), cx);
            view.set_zone_mask(mask, cx);
            view.set_original_visible(visible(PanelId::OriginalImage), cx);
        });
    }

    fn sync_layout(&mut self, cx: &mut Context<Self>) {
        self.sync_photo_panels(cx);
        for host in &mut self.hosts {
            host.sync(&self.layout, cx);
        }
        for id in self.layout.ids() {
            let controls = self.controls.panel(id);
            let pinned = self.layout.panel(id).pinned;
            // The pin and the grip both draw from this.
            controls.pinned.set(pinned, &controls.pin, cx);
            controls.collapsed.set(self.layout.panel(id).collapsed, &controls.collapse, cx);
            controls.grip.update(cx, |_, cx| cx.notify());
        }
        let held = self.layout.all_pinned();
        self.controls.toolbar_held.set(held, &self.controls.toolbar_grip, cx);
        cx.notify();
    }

    /// A command from a panel's dock menu.
    fn panel_command(&mut self, id: PanelId, command: &str, cx: &mut Context<Self>) {
        let area = self.area;
        self.change(cx, |layout| match command {
            "left" => layout.dock(id, Side::Left),
            "right" => layout.dock(id, Side::Right),
            "float" => layout.float(id, area),
            "reset" => layout.reset(id, area),
            _ => {}
        });
    }

    /// A command from the Panels menu: an action, or the key of a panel to show or hide.
    fn panels_command(&mut self, command: &str, cx: &mut Context<Self>) {
        let mut reveal = None;
        match command {
            "new-panel" => {
                let id = self.layout.add_blank_panel(self.area);
                self.controls.add_panel(id, &self.look, cx);
                self.surround_hidden = false;
            }
            "pin-all" => self.layout.pin_all(!self.layout.all_pinned()),
            "reset-layout" => {
                self.layout = Layout::default();
                self.controls.retain_built_ins();
            }
            key => {
                let selected = self.layout.ids().find(|id| id.key() == key);
                if let Some(id) = selected {
                    let hidden = !self.layout.panel(id).hidden;
                    self.layout.set_hidden(id, hidden);
                    if !hidden {
                        self.surround_hidden = false;
                        reveal = Some(id);
                    }
                }
            }
        }
        self.sync_layout(cx);
        if let Some(id) = reveal {
            for host in &self.hosts {
                host.reveal(id, cx);
            }
        }
        self.sync_panels_menu(cx);
    }

    fn close_panel(&mut self, id: PanelId, cx: &mut Context<Self>) {
        self.change(cx, |layout| layout.set_hidden(id, true));
        self.sync_panels_menu(cx);
    }

    fn sync_panels_menu(&mut self, cx: &mut Context<Self>) {
        let items = controls::panels_items(&self.layout);
        self.controls.panels_menu.update(cx, |menu, cx| menu.set_items(items, cx));
    }

    fn toggle_tray(&mut self, cx: &mut Context<Self>) {
        self.tray_open = !self.tray_open;
        self.controls.presets_open.set(self.tray_open, &self.controls.presets, cx);
        cx.notify();
    }

    fn toggle_surround(&mut self, _: &ToggleSurround, _: &mut Window, cx: &mut Context<Self>) {
        self.surround_hidden = !self.surround_hidden;
        self.sync_photo_panels(cx);
        cx.notify();
    }

    fn toggle_full_screen(&mut self, _: &ToggleFullScreen, window: &mut Window, cx: &mut Context<Self>) {
        match self.full_screen.take() {
            Some(full_screen) => {
                if full_screen.entered_window {
                    toggle_screen_cover(window);
                }
            }
            None => {
                // A window in the system's full screen already covers the screen.
                let entered_window = !window.is_fullscreen();
                if entered_window {
                    toggle_screen_cover(window);
                }
                self.full_screen = Some(FullScreen { entered_window });
            }
        }
        self.sync_photo_panels(cx);
        let insets = if self.full_screen.is_some() {
            Default::default()
        } else {
            fit_insets()
        };
        self.viewport.update(cx, |viewport, cx| viewport.set_fit_insets(insets, cx));
        cx.notify();
    }

    fn history(&self, direction: Direction, cx: &mut Context<Self>) {
        self.viewport.update(cx, |v, cx| v.history(direction, cx));
    }

    /// Keep tracking the pointer even if a panel disappears during an edit.
    fn edit_capture(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.entity();
        let viewport = self.viewport.clone();
        gpui::canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, _, cx| {
                    if phase.capture()
                        && event.button == gpui::MouseButton::Left
                        && let Some(d) = viewport.read(cx).editor_snapshot().draft
                    {
                        viewport.update(cx, |v, cx| {
                            v.end_temporary_pan(cx);
                            v.finish_edit(d.tool, cx);
                        });
                    }
                });
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                    if !phase.capture() {
                        return;
                    }
                    let viewport = &owner.read(cx).viewport;
                    let Some(draft) = viewport.read(cx).editor_snapshot().draft else {
                        return;
                    };
                    if event.pressed_button == Some(gpui::MouseButton::Left) {
                        if draft.suspended
                            && viewport.clone().update(cx, |v, cx| v.move_temporary_pan(event.position, cx))
                        {
                            cx.stop_propagation();
                        }
                    } else {
                        // A move without the pressed button means the release was lost.
                        owner.update(cx, |this, cx| {
                            if this.cancel_edit(cx) {
                                cx.stop_active_drag(window);
                            }
                        });
                    }
                });
            },
        )
        .absolute()
    }

    fn cancel_edit(&mut self, cx: &mut Context<Self>) -> bool {
        self.viewport.update(cx, |v, cx| v.cancel_edit(cx))
    }

    fn slider_event(
        &mut self,
        tool: Tool,
        event: &xgpui_luma::controls::slider::SliderEvent,
        update: impl FnOnce(f32) -> Update,
        cx: &mut Context<Self>,
    ) {
        use xgpui_luma::controls::slider::SliderEvent;
        self.viewport.update(cx, |v, cx| {
            // A captured control may keep sending events after Escape or
            // disconnect. A late value cannot start a second transaction.
            let draft = v.editor_snapshot().draft;
            let stale = self.slider_drag.is_some_and(|id| draft.is_none_or(|d| d.id != id));
            if matches!(event, SliderEvent::Commit { .. } | SliderEvent::DragEnded { .. }) {
                self.slider_drag = None;
            }
            if stale {
                cx.notify();
                return;
            }
            match event {
                // A track press can change the value before DragStarted. Keyboard steps
                // send ValueChanged followed by Commit without a pointer gesture.
                SliderEvent::ValueChanged { value, .. } => {
                    if draft.is_none() {
                        v.begin_edit(tool, cx);
                    }
                    v.update_edit(tool, update(*value), cx);
                }
                SliderEvent::DragStarted { .. } => {
                    if draft.is_none() {
                        v.begin_edit(tool, cx);
                    }
                    self.slider_drag = v.editor_snapshot().draft.filter(|d| d.tool == tool).map(|d| d.id);
                }
                SliderEvent::Commit { .. } => v.finish_edit(tool, cx),
                SliderEvent::DragEnded { .. } if v.editor_snapshot().draft.is_some_and(|d| d.tool == tool) => {
                    // DragEnded without a preceding Commit means the control lost capture.
                    v.cancel_edit(cx);
                }
                _ => {}
            }
        });
    }

    fn exit_full_screen(&mut self, _: &ExitFullScreen, window: &mut Window, cx: &mut Context<Self>) {
        if self.cancel_edit(cx) {
            cx.stop_active_drag(window);
            return;
        }
        if self.dragging_panel.is_some() && cx.stop_active_drag(window) {
            return;
        }
        if self.full_screen.is_some() {
            self.toggle_full_screen(&ToggleFullScreen, window, cx);
        } else {
            cx.propagate();
        }
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.look.set_mode(match self.look.mode() {
            ThemeMode::Light => ThemeMode::Dark,
            ThemeMode::Dark => ThemeMode::Light,
        });
        self.masks.sync_theme(&self.look);
        cx.bump_luma_theme_revision();
        self.viewport.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// Have the window's native controls follow the theme.
    #[cfg(target_os = "macos")]
    fn sync_native_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self.look.mode();
        if cx.is_test() || self.native_mode == Some(mode) {
            return;
        }
        self.native_mode = Some(mode);
        window.defer(cx, move |window, _| {
            if let Err(error) = opencr_core::native_appearance::sync(window, mode) {
                log::warn!("could not synchronize bwlab's native appearance: {error:#}");
            }
            window.refresh();
        });
    }

    fn top_bar(&self, chrome: &LumaChrome, cx: &App) -> impl IntoElement {
        let file = self.viewport.read(cx).file_name().cloned();
        div()
            .flex_none()
            .h(px(TOP_BAR))
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .bg(chrome.panel_background)
            .border_b_1()
            .border_color(chrome.border)
            .child(div().font_weight(gpui::FontWeight::BOLD).child("BW Lab"))
            .child(div().flex_1().min_w_0().text_color(chrome.muted_text).children(file))
            .child(self.controls.panels_menu.clone())
            .children(self.controls.top_bar.iter().cloned())
    }

    /// The photo stays on the solid background. Shift+Tab only toggles the controls
    /// above it. Luma presents popups above the workspace.
    fn work_area(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(div().debug_selector(|| "photo".into()).absolute().inset_0().child(self.viewport.clone()));
        if self.surround_hidden {
            return surface;
        }
        let panels = self.panel_layers(window, cx);
        surface
            .children(self.tray_open.then(|| self.tray()))
            .child(self.presets_bar())
            // Keep the toolbar reachable, but let a panel drop land over it.
            .when(self.dragging_panel.is_some(), |surface| surface.child(self.toolbar(cx)))
            .children(panels)
            .when(self.dragging_panel.is_none(), |surface| surface.child(self.toolbar(cx)))
            .on_drag_move(cx.listener(|_, _: &gpui::DragMoveEvent<hosts::PanelDrag>, _, cx| cx.notify()))
            .on_drag_move(cx.listener(|this, event, _, cx| this.drag(event, cx)))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        self.sync_native_appearance(window, cx);
        let viewport = window.viewport_size();
        self.area = [viewport.width.as_f32(), (viewport.height.as_f32() - TOP_BAR).max(0.0)];
        let chrome = self.look.chrome();
        let root = div()
            .luma_focus_scope(&self.focus_scope)
            .on_action(cx.listener(|this, _: &opencr_core::Open, _, cx| this.open_file(cx)))
            // Focused Luma buttons bind Space to ActivateControl. Only claim it
            // while a desktop interaction owns the pointer.
            .capture_action(cx.listener(|this, action: &ActivateControl, window, cx| {
                if action.key.as_ref() == "space"
                    && this.viewport.update(cx, |v, cx| v.begin_temporary_pan(window.mouse_position(), cx))
                {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "space"
                    && event.keystroke.modifiers == gpui::Modifiers::default()
                    && this.viewport.update(cx, |v, cx| v.begin_temporary_pan(window.mouse_position(), cx))
                {
                    cx.stop_propagation();
                }
            }))
            .capture_key_up(cx.listener(|this, event: &gpui::KeyUpEvent, _, cx| {
                if event.keystroke.key == "space" && this.viewport.update(cx, |v, cx| v.end_temporary_pan(cx)) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(Self::toggle_surround))
            .on_action(cx.listener(Self::toggle_full_screen))
            .capture_any_mouse_down(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                if event.button == gpui::MouseButton::Left {
                    this.cancel_edit(cx);
                    this.slider_drag = None;
                }
            }))
            .child(self.edit_capture(cx))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.history(Direction::Undo, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.history(Direction::Redo, cx)))
            .on_action(cx.listener(Self::exit_full_screen))
            .size_full()
            .flex()
            .flex_col()
            .text_color(chrome.body_text)
            .font_family(style::FONT)
            .text_size(px(13.0));
        if self.full_screen.is_some() {
            let photo = div().debug_selector(|| "photo".into()).size_full().child(self.viewport.clone());
            return root.bg(gpui::black()).child(photo);
        }
        root.bg(chrome.content_background)
            .child(self.top_bar(&chrome, cx))
            .child(self.work_area(window, cx))
    }
}
