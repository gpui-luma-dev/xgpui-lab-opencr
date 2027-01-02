//! Desktop adapter. Project drafts and history into the same rendering paths as single edits.
use super::*;
use crate::editor::{ContextId, Direction, Document, Draft, Edit, Snapshot, Tool, TransactionId, Update};
use crate::engine::levels::BasicAdjustments;
use crate::editor::operations::{Operation, OperationId, Outcome, Status};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum EditOrigin {
    Desktop,
    External,
}

pub(super) const DESKTOP: ContextId = ContextId(0);

/// Only pointer capture lives here. The session keeps the suspended draft.
pub(super) struct TemporaryPan {
    transaction: TransactionId,
    last: Point<Pixels>,
}

impl Viewport {
    pub fn begin_temporary_pan(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if self.temporary_pan.is_some() {
            return true;
        }
        let Some(draft) = self.editor_snapshot().draft.filter(|d| d.owner == DESKTOP && !d.suspended) else {
            return false;
        };
        if self.desktop_transition(cx, |s| s.suspend(DESKTOP, draft.id, true)).is_err() {
            return false;
        }
        self.temporary_pan = Some(TemporaryPan { transaction: draft.id, last: at });
        cx.notify();
        true
    }

    pub fn move_temporary_pan(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(pan) = &mut self.temporary_pan else {
            return false;
        };
        let last = std::mem::replace(&mut pan.last, position);
        self.pan_between(last, position, cx);
        true
    }

    pub fn end_temporary_pan(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(pan) = self.temporary_pan.take() else {
            return false;
        };
        // Never resume or cancel a replacement interaction on a delayed key release.
        if self.editor_snapshot().draft.is_some_and(|d| d.owner == DESKTOP && d.id == pan.transaction)
            && self.desktop_transition(cx, |s| s.suspend(DESKTOP, pan.transaction, false)).is_err()
        {
            self.cancel_edit(cx);
        }
        cx.notify();
        true
    }

    fn advance_editor_clock(&mut self, cx: &Context<Self>) -> std::time::Duration {
        let now = cx.background_executor().now();
        let elapsed = now.duration_since(*self.editor_origin.get_or_insert(now));
        self.editor.advance_to(elapsed);
        elapsed
    }

    /// The timer can be queued behind this input. Resolve deadlines first so
    /// an expired lease cannot block the edit or a late commit satisfy a wait.
    pub(super) fn desktop_transition<T>(
        &mut self,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut crate::editor::Session) -> T,
    ) -> T {
        if self.editor.next_deadline().is_some() {
            let busy = self.editor_snapshot().busy;
            self.advance_editor_clock(cx);
            if busy && !self.editor_snapshot().busy {
                cx.notify();
            }
        }
        self.editor.transition(apply)
    }

    /// Trusted embedding boundary for the current photo. Give the caller of a
    /// script only Host::client's scoped handle. Never block here waiting for work.
    pub fn with_editor<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut crate::editor::clients::Host) -> R,
    ) -> Option<R> {
        if !self.has_image() {
            return None;
        }
        let before = self.editor_snapshot();
        let old_view = self.view_state();
        let elapsed = self.advance_editor_clock(cx);
        let result = f(&mut self.editor);
        let after = self.editor_snapshot();
        if before.active_tool != after.active_tool {
            self.drag = None;
            self.gradient = Default::default();
        }
        // A trusted owner disconnect can retire the desktop draft without
        // changing committed values. Remove its projected pixels and capture.
        if let Some(d) = before.draft.filter(|d| d.owner == DESKTOP)
            && after.draft.is_none_or(|next| next.id != d.id)
        {
            self.discard_draft_preview(d, cx);
        } else if before.committed != after.committed {
            self.project_edit(before.committed, EditOrigin::External, cx);
        } else if before != after {
            cx.notify();
        }
        // A trusted embedding may also update the desktop context directly.
        let view = self.view_state();
        if view != old_view {
            self.sync_compare_handle(old_view.comparison, cx);
            if view.show_original != old_view.show_original {
                self.apply_denoise();
                self.request_histogram(cx);
            }
            if view.histogram_visible && !old_view.histogram_visible {
                self.start_histogram_if_needed(cx);
            }
            self.render_frame(cx);
            cx.notify();
        }
        // Intermediate commits can retire jobs even if Undo restores the same values.
        if before.revision != after.revision || view != old_view {
            self.renew_outputs(cx);
        }
        self.schedule_editor_timer(elapsed, cx);
        self.finish_replacement(cx);
        Some(result)
    }

    fn schedule_editor_timer(&mut self, elapsed: std::time::Duration, cx: &mut Context<Self>) {
        self.editor_timer = self.editor.next_deadline().map(|deadline| {
            let delay = cx.background_executor().timer(deadline.saturating_sub(elapsed));
            cx.spawn(async move |view, cx| {
                delay.await;
                let _ = view.update(cx, |v, cx| {
                    v.with_editor(cx, |_| ());
                });
            })
        });
    }

    pub fn desktop_can_edit(&self) -> bool {
        self.has_image()
            && self.editor.session().lifecycle() == crate::editor::Lifecycle::Ready
            && self.editor_snapshot().draft.is_none_or(|draft| draft.owner == DESKTOP)
    }

    pub fn histogram_operation(&self) -> Option<Operation> {
        self.editor.session().operation(self.histogram.latest?)
    }

    pub fn preview_operation(&self) -> Option<Operation> {
        self.editor.session().operation(self.jpeg_preview.latest?)
    }

    pub(super) fn obsolete(&self, id: Option<OperationId>) -> bool {
        id.is_some_and(|id| {
            let Some(op) = self.editor.session().operation(id) else {
                return true;
            };
            op.status == Status::Finished(Outcome::Superseded)
                || op.input.draft.is_some_and(|(id, _)| self.editor_snapshot().draft.is_none_or(|d| d.id != id))
        })
    }

    // Commit can leave the visible values unchanged while retiring the draft's jobs.
    fn renew_outputs(&mut self, cx: &mut Context<Self>) {
        if self.editor.session().lifecycle() != crate::editor::Lifecycle::Ready {
            return;
        }
        if self.obsolete(self.histogram.latest) {
            self.request_histogram(cx);
        }
        if self.obsolete(self.jpeg_preview.latest) {
            self.render_frame(cx);
        }
    }

    pub fn editor_snapshot(&self) -> Snapshot {
        self.editor.session().snapshot(DESKTOP)
    }

    pub(super) fn displayed_document(&self) -> Document {
        let state = self.editor_snapshot();
        state.draft.filter(|d| d.owner == DESKTOP).map_or(state.committed, |d| d.document)
    }

    pub fn active_basic(&self) -> BasicAdjustments {
        self.displayed_document().basic(self.editor_snapshot().target)
    }

    pub(super) fn project_edit(&mut self, before: Document, origin: EditOrigin, cx: &mut Context<Self>) {
        let after = self.displayed_document();
        if before.mask != after.mask || before.layers != after.layers {
            if after.mask.is_none() {
                self.gradient = Default::default();
                if origin == EditOrigin::Desktop {
                    self.update_view(|v| v.gradient_overlay = false);
                }
            }
            self.project_adjustments(
                Adjustments { gradient_mask: after.mask, gradient_layers: after.layers, ..self.adjust },
                origin,
                cx,
            );
        }
        if before.levels != after.levels {
            self.levels_changed(origin, cx);
        }
        cx.notify();
    }

    pub fn edit_basic(&mut self, edit: Edit, cx: &mut Context<Self>) {
        self.apply_edit(edit, cx);
    }

    pub fn apply_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let state = self.editor_snapshot();
        if self.has_image() && self.desktop_transition(cx, |s| s.apply(DESKTOP, state.command(edit))).is_ok() {
            self.project_edit(state.committed, EditOrigin::Desktop, cx);
        }
    }

    pub fn history(&mut self, direction: Direction, cx: &mut Context<Self>) {
        let state = self.editor_snapshot();
        if self.desktop_transition(cx, |s| s.traverse(DESKTOP, direction, state.revision)).is_ok() {
            self.project_edit(state.committed, EditOrigin::Desktop, cx);
        }
    }

    pub fn begin_edit(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.has_image()
            && self.desktop_transition(cx, |s| s.begin(DESKTOP, s.snapshot(DESKTOP).revision, tool)).is_ok()
        {
            cx.notify();
        }
    }

    pub fn update_edit(&mut self, tool: Tool, value: Update, cx: &mut Context<Self>) {
        if let Some(d) = self.editor_snapshot().draft
            && d.tool == tool
            && self.desktop_transition(cx, |s| s.update(DESKTOP, d.id, value)).is_ok()
        {
            self.project_edit(d.document, EditOrigin::Desktop, cx);
        }
    }

    pub fn finish_edit(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if let Some(d) = self.editor_snapshot().draft
            && d.tool == tool
            && self.desktop_transition(cx, |s| s.commit(DESKTOP, d.id)).is_ok()
        {
            self.end_gradient_drag();
            self.jpeg_preview.end_draft(d.id, Some(d.updates), cx);
            self.histogram.end_draft(d.id, Some(d.updates));
            self.renew_outputs(cx);
            cx.notify();
        }
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(d) = self.editor_snapshot().draft else {
            return false;
        };
        if self.desktop_transition(cx, |s| s.cancel(DESKTOP, d.id)).is_err() {
            return false;
        }
        self.discard_draft_preview(d, cx);
        true
    }

    fn discard_draft_preview(&mut self, d: Draft, cx: &mut Context<Self>) {
        self.temporary_pan = None;
        self.end_gradient_drag();
        self.jpeg_preview.end_draft(d.id, None, cx);
        self.histogram.end_draft(d.id, None);
        if self.editor.session().lifecycle() == crate::editor::Lifecycle::Ready {
            self.project_edit(d.document, EditOrigin::Desktop, cx);
            self.renew_outputs(cx);
        } else {
            let doc = self.editor_snapshot().committed;
            self.adjust.gradient_mask = doc.mask;
            self.adjust.gradient_layers = doc.layers;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests;
