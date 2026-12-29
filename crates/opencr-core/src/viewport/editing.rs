//! Desktop adapter. Project drafts and history into the same rendering paths as single edits.
use super::*;
use crate::editor::{ContextId, Direction, Document, Edit, Snapshot, Tool, Update};
use crate::engine::levels::BasicAdjustments;
use crate::editor::operations::{Operation, OperationId, Outcome, Status};

pub(super) const DESKTOP: ContextId = ContextId(0);

impl Viewport {
    pub fn histogram_operation(&self) -> Option<Operation> {
        self.editor.operation(self.histogram.latest?)
    }

    pub fn preview_operation(&self) -> Option<Operation> {
        self.editor.operation(self.jpeg_preview.latest?)
    }

    pub(super) fn obsolete(&self, id: Option<OperationId>) -> bool {
        id.is_some_and(|id| {
            let Some(op) = self.editor.operation(id) else {
                return true;
            };
            op.status == Status::Finished(Outcome::Superseded)
                || op.input.draft.is_some_and(|(id, _)| self.editor_snapshot().draft.is_none_or(|d| d.id != id))
        })
    }

    // Commit can leave the visible values unchanged while retiring the draft's jobs.
    fn renew_outputs(&mut self, cx: &mut Context<Self>) {
        if self.obsolete(self.histogram.latest) {
            self.request_histogram(cx);
        }
        if self.obsolete(self.jpeg_preview.latest) {
            self.render_frame(cx);
        }
    }

    pub fn editor_snapshot(&self) -> Snapshot {
        self.editor.snapshot(DESKTOP)
    }

    pub(super) fn displayed_document(&self) -> Document {
        let state = self.editor_snapshot();
        state.draft.filter(|d| d.owner == DESKTOP).map_or(state.committed, |d| d.document)
    }

    pub fn active_basic(&self) -> BasicAdjustments {
        self.displayed_document().basic(self.editor_snapshot().target)
    }

    fn project_edit(&mut self, before: Document, cx: &mut Context<Self>) {
        let after = self.displayed_document();
        if before.mask != after.mask {
            if after.mask.is_none() {
                self.gradient = Default::default();
            }
            self.project_adjustments(Adjustments { gradient_mask: after.mask, ..self.adjust }, cx);
        }
        if before.levels != after.levels {
            self.levels_changed(cx);
        }
        cx.notify();
    }

    pub fn edit_basic(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let state = self.editor_snapshot();
        if self.has_image() && self.editor.apply(DESKTOP, state.command(edit)).is_ok() {
            self.project_edit(state.committed, cx);
        }
    }

    pub fn history(&mut self, direction: Direction, cx: &mut Context<Self>) {
        let state = self.editor_snapshot();
        if self.editor.traverse(DESKTOP, direction, state.revision).is_ok() {
            self.project_edit(state.committed, cx);
        }
    }

    pub fn begin_edit(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.has_image() && self.editor.begin(DESKTOP, self.editor_snapshot().revision, tool).is_ok() {
            cx.notify();
        }
    }

    pub fn update_edit(&mut self, tool: Tool, value: Update, cx: &mut Context<Self>) {
        if let Some(d) = self.editor_snapshot().draft
            && d.tool == tool
            && self.editor.update(DESKTOP, d.id, value).is_ok()
        {
            self.project_edit(d.document, cx);
        }
    }

    pub fn finish_edit(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if let Some(d) = self.editor_snapshot().draft
            && d.tool == tool
            && self.editor.commit(DESKTOP, d.id).is_ok()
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
        if self.editor.cancel(DESKTOP, d.id).is_err() {
            return false;
        }
        self.end_gradient_drag();
        self.jpeg_preview.end_draft(d.id, None, cx);
        self.histogram.end_draft(d.id, None);
        self.project_edit(d.document, cx);
        self.renew_outputs(cx);
        true
    }
}
