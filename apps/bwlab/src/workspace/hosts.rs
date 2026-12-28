//! ListBox behavior without list chrome. The floating layer shares the drag scope
//! so a drop there is a regular transfer with a pointer-relative position.
use gpui::{AnyElement, Context, SharedString, Window, Stateful, Div, div, prelude::*, px};
use xgpui_luma::controls::listbox::{ListBoxAxis, ListBoxControl, ListBoxSnapshot, ListBoxState, SelectionMode};
use xgpui_luma::infra::drag_drop::{DragDropEvent, DropProposal, KeyedDrag, KeyedDropTarget};
use xgpui_luma_look_radix::SemanticRole;

use super::{TOP_BAR, Workspace};
use crate::layout::{GAP, LEFT_COLUMN, Layout, PanelId, RIGHT_COLUMN, Rect, Side};

pub(super) type PanelDrag = KeyedDrag<Option<Side>, PanelId>;

fn target(
    surface: Stateful<Div>,
    side: Option<Side>,
    before: Option<PanelId>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    KeyedDropTarget::new(cx.entity_id(), side, before).bind(surface, cx, Workspace::drop_panel)
}

fn marker(
    surface: Stateful<Div>,
    side: Side,
    before: Option<PanelId>,
    accent: gpui::Hsla,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let scope = cx.entity_id();
    target(surface.border_color(accent.opacity(0.0)), Some(side), before, cx).drag_over::<PanelDrag>(
        move |style, drag, _, _| {
            if drag.accepts(scope) {
                style.border_color(accent)
            } else {
                style
            }
        },
    )
}

type List = ListBoxControl<Workspace, PanelId, PanelId>;

pub(super) struct Host {
    side: Option<Side>,
    list: List,
}

impl Host {
    pub fn new(side: Option<Side>, layout: &Layout, cx: &mut Context<Workspace>) -> Self {
        let state = ListBoxState::try_new(layout.members(side), |id| *id, SelectionMode::None).unwrap();
        let list = ListBoxControl::new(
            state,
            |_, _, _, _| {},
            |id| SharedString::from(id.key()).into(),
            |id| id.title().into(),
            cx,
        );
        Self { side, list }
    }

    pub fn reveal(&self, id: PanelId, cx: &mut Context<Workspace>) {
        if self.side.is_some() && self.list.state.visible_index(&id).is_some() {
            self.list.scroll_to(id, cx);
        }
    }

    pub fn sync(&mut self, layout: &Layout, cx: &mut Context<Workspace>) {
        if self.list.state.snapshot().items().iter().copied().eq(layout.members(self.side)) {
            return;
        }
        let snapshot = ListBoxSnapshot::try_new(layout.members(self.side), |id| *id).unwrap();
        let update = self.list.state.replace_snapshot(snapshot);
        self.list.handle_update(&update, cx);
    }
}

impl Workspace {
    pub(super) fn panel_drag_event(&mut self, event: DragDropEvent<Option<Side>, PanelId>, cx: &mut Context<Self>) {
        self.dragging_panel = match event {
            DragDropEvent::DragStarted { item_keys, .. } => item_keys.first().copied(),
            DragDropEvent::DragEnded { .. } => None,
            _ => return,
        };
        cx.notify();
    }

    fn panel_position(&self, window: &Window) -> [f32; 2] {
        let at = window.mouse_position() - self.grab;
        [at.x.as_f32(), at.y.as_f32() - TOP_BAR]
    }

    fn drop_panel(
        &mut self,
        proposal: DropProposal<Option<Side>, PanelId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = proposal.keys()[0];
        let before = proposal.before().copied();
        self.dragging_panel = None;
        if !self.layout.members(*proposal.source()).any(|key| key == id)
            || self.layout.panel(id).pinned
            || before.is_some_and(|key| !self.layout.members(*proposal.target()).any(|item| item == key))
        {
            proposal.rejected("Panel or destination changed");
            cx.notify();
            return;
        }
        let previous = self.layout.clone();
        if let Some(side) = *proposal.target() {
            self.layout.insert(id, side, before);
        } else {
            self.layout.move_to(id, self.panel_position(window), self.area);
        }
        self.sync_layout(cx);
        proposal.committed(previous != self.layout, vec![id]);
    }

    pub(super) fn panel_layers(&mut self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let geometry = self.layout.arrange(self.area).into_iter().collect::<std::collections::BTreeMap<_, _>>();
        let mut layers = Vec::new();
        let mut floats = Vec::new();
        let accent = self.look.resolve_role(SemanticRole::Focus).hsla();
        let dragging = self.dragging_panel.is_some();
        for index in 0..self.hosts.len() {
            let host = &mut self.hosts[index];
            let side = host.side;
            let parts = host.list.render_parts();
            let keys = parts.state.snapshot().items().to_vec();
            let Some(side) = side else {
                for id in keys {
                    if self.dragging_panel != Some(id) {
                        floats.push(self.panel(id, geometry[&id], cx));
                    }
                }
                if dragging {
                    let canvas = div()
                        .id("float-drop")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(LEFT_COLUMN))
                        .right(px(RIGHT_COLUMN));
                    layers.push(target(canvas, None, None, cx).into_any_element());
                }
                continue;
            };
            let column = if side == Side::Left { LEFT_COLUMN } else { RIGHT_COLUMN };
            let x = if side == Side::Left { 0.0 } else { self.area[0] - column };
            let name = if side == Side::Left { "left" } else { "right" };
            // The uncovered canvas must still receive wheel zoom below a short stack.
            let height = if dragging {
                self.area[1]
            } else if let Some(last) = keys.last() {
                let rect = geometry[last];
                self.area[1].min(rect.y + rect.height + GAP)
            } else {
                continue;
            };
            let mut stack = div()
                .id(SharedString::from(format!("{name}-rows")))
                .w_full()
                .h(px(height))
                .flex()
                .flex_col()
                .pt(px(GAP / 2.0))
                .when(!dragging, |stack| stack.pb(px(GAP / 2.0)));
            for (i, &id) in keys.iter().enumerate() {
                let rect = geometry[&id];
                // Keep the slot as a drop target. The actual panel is mounted once, above both stacks.
                let mut row = div().relative().flex_none().w_full().h(px(rect.height + GAP));
                if self.dragging_panel != Some(id) {
                    row = row.child(self.panel(id, Rect { x: GAP, y: GAP / 2.0, ..rect }, cx));
                }
                if dragging {
                    for (after, before) in [(false, Some(id)), (true, keys.get(i + 1).copied())] {
                        let zone = div()
                            .id(SharedString::from(format!("{name}-{i}-{after}")))
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(px((rect.height + GAP) / 2.0))
                            .when_else(after, |z| z.bottom_0().border_b(px(2.0)), |z| z.top_0().border_t(px(2.0)));
                        row = row.child(marker(zone, side, before, accent, cx));
                    }
                }
                stack = stack.child(row);
            }
            let parts = self.hosts[index].list.render_parts();
            let mut surface = div().id(name).absolute().top_0().left(px(x)).w(px(column)).h(px(height));
            if dragging {
                let tail = div().id(SharedString::from(format!("{name}-end"))).flex_1().w_full().border_t(px(2.0));
                stack = stack.child(marker(tail, side, None, accent, cx));
                surface = target(surface, Some(side), keys.first().copied(), cx);
                let scope = cx.entity_id();
                stack = parts
                    .scroll
                    .bind_drag_auto_scroll(stack, ListBoxAxis::Vertical, move |drag: &PanelDrag| drag.accepts(scope));
            }
            layers.push(parts.scroll.bind(surface, stack, parts.state).into_any_element());
        }
        if let Some(id) = self.dragging_panel {
            floats.extend(layers);
            if let Some(rect) = geometry.get(&id) {
                let [x, y] = self.panel_position(window);
                floats.push(self.panel(id, Rect { x, y, ..*rect }, cx));
            }
            floats
        } else {
            layers.extend(floats);
            layers
        }
    }
}
