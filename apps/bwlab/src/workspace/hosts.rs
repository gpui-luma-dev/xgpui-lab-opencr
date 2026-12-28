//! ListBox behavior without list chrome. The floating layer shares the drag scope
//! so a drop there is a regular transfer with a pointer-relative position.
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};
use xgpui_luma::controls::listbox::{
    ListBoxAxis, ListBoxControl, ListBoxDragDrop, ListBoxDragDropBinding, ListBoxDropProposal, ListBoxSnapshot,
    ListBoxState, SelectionMode,
};
use xgpui_luma_look_radix::{Look, listbox_surface_template};

use super::{TOP_BAR, Workspace};
use crate::layout::{GAP, LEFT_COLUMN, Layout, PanelId, RIGHT_COLUMN, Rect, Side};

pub(super) type Binding = ListBoxDragDropBinding<Workspace, PanelId>;
type List = ListBoxControl<Workspace, PanelId, PanelId>;

pub(super) struct Host {
    side: Option<Side>,
    list: List,
}

impl Host {
    pub fn new(side: Option<Side>, layout: &Layout, cx: &mut Context<Workspace>) -> Self {
        let state = ListBoxState::try_new(layout.members(side), |id| *id, SelectionMode::None).unwrap();
        let config = ListBoxDragDrop::new(cx.entity_id(), Workspace::drop_panel);
        let list = ListBoxControl::new(
            state,
            |_, _, _, _| {},
            |id| SharedString::from(id.key()).into(),
            |id| id.title().into(),
            cx,
        )
        .drag_drop(config)
        .on_drag_started(cx, |this, _, _, cx| {
            this.dragging_panel = true;
            cx.notify();
        })
        .on_drag_ended(cx, |this, _, _, _, cx| {
            this.dragging_panel = false;
            cx.notify();
        });
        Self { side, list }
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

fn panel_drag_look(look: &Look) -> xgpui_luma::controls::listbox::ListBoxDragLook {
    // ListBox renders a tooltip-sized label and reads its width and padding from the look.
    listbox_surface_template(look).drag_look()
}

impl Workspace {
    fn drop_panel(&mut self, proposal: ListBoxDropProposal<PanelId>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(&id) = proposal.keys().first() else { return };
        let source = self.hosts.iter().find(|h| h.list.drag_drop_id() == proposal.source());
        let Some(target) = self.hosts.iter().find(|h| h.list.drag_drop_id() == proposal.target()) else {
            return;
        };
        let before = proposal.before().copied();
        if !source.is_some_and(|h| h.list.state.snapshot().items().contains(&id))
            || self.layout.panel(id).pinned
            || before.is_some_and(|key| !target.list.state.snapshot().items().contains(&key))
        {
            proposal.rejected("Panel or destination changed", cx);
            return;
        }
        let previous = self.layout.clone();
        if let Some(side) = target.side {
            self.layout.insert(id, side, before);
        } else {
            let at = window.mouse_position() - self.grab;
            self.layout.move_to(id, [at.x.as_f32(), at.y.as_f32() - TOP_BAR], self.area);
        }
        self.sync_layout(cx);
        proposal.committed(previous != self.layout, vec![id], cx);
    }

    pub(super) fn panel_layers(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let geometry = self.layout.arrange(self.area).into_iter().collect::<std::collections::BTreeMap<_, _>>();
        let mut layers = Vec::new();
        let mut floats = Vec::new();
        let drag = panel_drag_look(&self.look);
        let accent = drag.marker_color;
        for index in 0..self.hosts.len() {
            let host = &mut self.hosts[index];
            let side = host.side;
            let parts = host.list.render_parts();
            let binding = parts.drag_drop.unwrap().preview_style(drag.preview.clone());
            let keys = parts.state.snapshot().items().to_vec();
            let Some(side) = side else {
                for id in keys {
                    floats.push(self.panel(id, geometry[&id], &binding, cx));
                }
                if self.dragging_panel {
                    let canvas = div()
                        .id("float-drop")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(LEFT_COLUMN))
                        .right(px(RIGHT_COLUMN));
                    layers.push(binding.bind_target(canvas, None, cx).into_any_element());
                }
                continue;
            };
            let column = if side == Side::Left { LEFT_COLUMN } else { RIGHT_COLUMN };
            let x = if side == Side::Left { 0.0 } else { self.area[0] - column };
            let name = if side == Side::Left { "left" } else { "right" };
            // The uncovered canvas must still receive wheel zoom below a short stack.
            let height = if self.dragging_panel {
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
                .when(!self.dragging_panel, |stack| stack.pb(px(GAP / 2.0)));
            for (i, &id) in keys.iter().enumerate() {
                let rect = geometry[&id];
                let mut row = div().relative().flex_none().w_full().h(px(rect.height + GAP)).child(self.panel(
                    id,
                    Rect { x: GAP, y: GAP / 2.0, ..rect },
                    &binding,
                    cx,
                ));
                if self.dragging_panel {
                    for (after, before) in [(false, Some(id)), (true, keys.get(i + 1).copied())] {
                        let zone = div()
                            .id(SharedString::from(format!("{name}-{i}-{after}")))
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(px((rect.height + GAP) / 2.0))
                            .border_color(accent.opacity(0.0))
                            .when_else(
                                after,
                                |z| z.bottom_0().border_b(px(drag.marker_width)),
                                |z| z.top_0().border_t(px(drag.marker_width)),
                            );
                        row = row.child(binding.highlight(binding.bind_target(zone, before, cx), accent));
                    }
                }
                stack = stack.child(row);
            }
            let parts = self.hosts[index].list.render_parts();
            let mut surface = div().id(name).absolute().top_0().left(px(x)).w(px(column)).h(px(height));
            if self.dragging_panel {
                let tail = div()
                    .id(SharedString::from(format!("{name}-end")))
                    .flex_1()
                    .w_full()
                    .border_t(px(drag.marker_width))
                    .border_color(accent.opacity(0.0));
                stack = stack.child(binding.highlight(binding.bind_target(tail, None, cx), accent));
                surface = binding.bind_target(surface, keys.first().copied(), cx);
                stack = binding.bind_viewport(stack, parts.scroll, ListBoxAxis::Vertical);
            }
            layers.push(parts.scroll.bind(surface, stack, parts.state).into_any_element());
        }
        // Let the insertion targets receive drops even if a floating card overlaps them.
        if self.dragging_panel {
            floats.extend(layers);
            floats
        } else {
            layers.extend(floats);
            layers
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgpui_luma::{style::PartRead, theme::ThemeMode};

    #[test]
    fn panel_drag_label_has_room_and_contrast_in_both_modes() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let look = crate::workspace::style::look(mode);
            let drag = panel_drag_look(&look);
            let root = drag.preview.root();
            assert!(root.number("max_width") >= 120.0, "label width {}", root.number("max_width"));
            assert!(root.number("padding_x") > 0.0 && root.number("padding_y") > 0.0);
            let bg = root.color("background");
            let fg = root.color("foreground");
            assert!(bg.a >= 0.95 && fg.a >= 0.95);
            assert!((fg.l - bg.l).abs() > 0.5);
        }
    }
}
