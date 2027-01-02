//! Shared history and exclusive drafts for BW Lab. Revisions cover the migrated
//! settings only. Each client selects a target independently of the shared values.
use crate::engine::{
    gradient::GradientMask,
    levels::{BasicAdjustments, Levels},
};
use std::collections::{BTreeMap, VecDeque};

mod adjustments;
pub use adjustments::{LevelEdit, MaskEdit};
pub mod view;
pub mod operations;
pub mod clients;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ContextId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Photo,
    Gradient,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Brightness,
    Whites,
    Highlights,
    Midtones,
    Shadows,
    Blacks,
    Contrast,
    Soft,
    Hard,
    AmplifyWhites,
    AmplifyBlacks,
}

impl Field {
    fn slot(self, b: &mut BasicAdjustments) -> &mut i8 {
        match self {
            Self::Brightness => &mut b.brightness,
            Self::Whites => &mut b.whites,
            Self::Highlights => &mut b.highlights,
            Self::Midtones => &mut b.midtones,
            Self::Shadows => &mut b.shadows,
            Self::Blacks => &mut b.blacks,
            Self::Contrast => &mut b.contrast.amount,
            Self::Soft => &mut b.contrast.soft,
            Self::Hard => &mut b.contrast.hard,
            Self::AmplifyWhites => &mut b.contrast.amplify_whites,
            Self::AmplifyBlacks => &mut b.contrast.amplify_blacks,
        }
    }

    pub fn value(self, mut basic: BasicAdjustments) -> i8 {
        *self.slot(&mut basic)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Levels(LevelEdit),
    Mask(MaskEdit),
    Set(Field, i8),
    ResetBrightness,
    ResetContrast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    SessionNotReady,
    UnsavedChanges,
    MissingGradient,
    GradientExists,
    NotRadial,
    OutOfRange,
    StaleRevision,
    StaleView,
    TargetChanged,
    ToolChanged,
    EditInProgress,
    WrongInteraction,
    Suspended,
    NoHistory,
    BatchTooLarge,
}

/// Capture both assumptions so a delayed command cannot follow a tool switch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Command {
    revision: u64,
    target: Target,
    edit: Edit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Document {
    pub levels: Levels,
    pub mask: Option<GradientMask>,
    pub layers: crate::engine::gradient::GradientLayers,
}

impl Document {
    pub(crate) fn remove_mask(&mut self) -> Result<(), Rejection> {
        self.mask.take().ok_or(Rejection::MissingGradient)?;
        if let Some(i) = self.layers.parked.iter().position(Option::is_some) {
            self.layers.selected = i;
            self.mask = self.layers.parked[i].take();
        } else {
            self.layers = Default::default();
        }
        Ok(())
    }

    fn focus_mask(&mut self, i: usize) {
        self.layers.parked[self.layers.selected] = self.mask.take();
        self.mask = self.layers.parked[i].take();
        self.layers.selected = i;
    }

    pub fn basic(self, target: Target) -> BasicAdjustments {
        match target {
            Target::Photo => self.levels.basic(),
            Target::Gradient => self.mask.expect("selected gradient exists").basic,
        }
    }

    fn edit(&mut self, target: Target, edit: Edit) -> Result<(), Rejection> {
        match edit {
            Edit::Levels(change) => change.apply(self),
            Edit::Mask(change) => change.apply(self),
            Edit::Set(field, value) => {
                adjustments::validate_percent(value)?;
                self.change_basic(target, |basic| *field.slot(basic) = value)
            }
            Edit::ResetBrightness => self.change_basic(target, |basic| {
                *basic = BasicAdjustments { contrast: basic.contrast, ..Default::default() };
            }),
            Edit::ResetContrast => self.change_basic(target, |basic| basic.contrast = Default::default()),
        }
    }

    fn change_basic(&mut self, target: Target, change: impl FnOnce(&mut BasicAdjustments)) -> Result<(), Rejection> {
        match target {
            Target::Photo => {
                let mut basic = self.levels.basic();
                change(&mut basic);
                self.levels = self.levels.with_basic(basic);
            }
            // An earlier command in the batch may have removed the selected mask.
            Target::Gradient => change(&mut self.mask.as_mut().ok_or(Rejection::MissingGradient)?.basic),
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Basic(Field),
    MaskSlider,
    Gradient,
    Levels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputRoute {
    Navigation,
    Tool(Tool),
    TemporaryPan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransactionId(u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draft {
    pub id: TransactionId,
    pub owner: ContextId,
    pub target: Target,
    pub tool: Tool,
    pub suspended: bool,
    pub updates: u64,
    pub document: Document,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Undo,
    Redo,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeId(u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: NodeId,
    pub author: ContextId,
    pub label: &'static str,
    pub levels_changed: bool,
    pub mask_changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    pub lifecycle: Lifecycle,
    pub revision: u64,
    pub target: Target,
    /// Idle choice, retained while an explicit manipulation takes input.
    pub active_tool: Option<Tool>,
    pub input_route: InputRoute,
    pub committed: Document,
    pub draft: Option<Draft>,
    /// Remains true when a client cannot see another writer’s draft.
    pub busy: bool,
    pub node: NodeId,
    pub modified: bool,
    pub undo: Option<Entry>,
    pub redo: Option<Entry>,
}

impl Snapshot {
    pub fn basic(self) -> BasicAdjustments {
        self.committed.basic(self.target)
    }

    pub fn command(self, edit: Edit) -> Command {
        Command { revision: self.revision, target: self.target, edit }
    }

    fn writable(self, revision: u64) -> Result<(), Rejection> {
        self.lifecycle.ensure_ready()?;
        if self.busy {
            return Err(Rejection::EditInProgress);
        }
        if self.revision != revision {
            return Err(Rejection::StaleRevision);
        }
        Ok(())
    }

    pub fn available(self, command: Command) -> Result<(), Rejection> {
        let mut doc = self.committed;
        self.stage(command, &mut doc)
    }

    fn stage(&self, command: Command, doc: &mut Document) -> Result<(), Rejection> {
        self.writable(command.revision)?;
        if self.target != command.target {
            return Err(Rejection::TargetChanged);
        }
        doc.edit(self.target, command.edit)
    }

    pub fn history(self, direction: Direction, revision: u64) -> Result<Entry, Rejection> {
        self.writable(revision)?;
        match direction {
            Direction::Undo => self.undo,
            Direction::Redo => self.redo,
        }
        .ok_or(Rejection::NoHistory)
    }
}

struct Change {
    entry: Entry,
    before: (NodeId, Document),
    after: Document,
}

// Each record contains only fixed-size settings. Never store pixels or UI state.
const MAX_HISTORY: usize = 256;
const MAX_BATCH: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lifecycle {
    #[default]
    Ready,
    Closing,
    Closed,
}

impl Lifecycle {
    fn ensure_ready(self) -> Result<(), Rejection> {
        if self == Self::Ready {
            Ok(())
        } else {
            Err(Rejection::SessionNotReady)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosePolicy {
    IfClean,
    Discard,
}

#[derive(Default)]
pub struct Session {
    lifecycle: Lifecycle,
    operations: operations::Operations,
    revision: u64,
    document: Document,
    view_sequence: u64,
    views: BTreeMap<ContextId, view::ViewState>,
    context_sequence: u64,
    active_tools: BTreeMap<ContextId, Tool>,
    targets: BTreeMap<ContextId, Target>,
    draft: Option<Draft>,
    next_transaction: u64,
    node: NodeId,
    saved: NodeId,
    history: VecDeque<Change>,
    cursor: usize,
}

impl Session {
    pub fn lifecycle(&self) -> Lifecycle {
        self.lifecycle
    }

    pub(crate) fn can_close_cleanly(&self) -> Result<(), Rejection> {
        if self.draft.is_some() {
            return Err(Rejection::EditInProgress);
        }
        // Undo can return to the saved node while a write of another node
        // is pending. Its success would move the save point during shutdown.
        if self.node != self.saved || self.operations.saving_other_node(self.node) {
            return Err(Rejection::UnsavedChanges);
        }
        Ok(())
    }

    /// Only the embedding can authorize discarding changes. Accepted file jobs
    /// retain their pinned inputs and finish before the session becomes closed.
    pub fn close(&mut self, policy: ClosePolicy) -> Result<Lifecycle, Rejection> {
        if self.lifecycle == Lifecycle::Ready {
            if policy == ClosePolicy::IfClean {
                self.can_close_cleanly()?;
            }
            self.lifecycle = Lifecycle::Closing;
            self.draft = None;
            self.active_tools.clear();
            self.targets.clear();
            self.operations.begin_close();
            self.finish_close();
        }
        Ok(self.lifecycle)
    }

    fn finish_close(&mut self) {
        if self.lifecycle == Lifecycle::Closing && self.operations.drained() {
            self.lifecycle = Lifecycle::Closed;
        }
    }

    pub fn snapshot(&self, context: ContextId) -> Snapshot {
        let active_tool = self.active_tools.get(&context).copied();
        let input_route = match self.draft.filter(|d| d.owner == context) {
            Some(d) if d.suspended => InputRoute::TemporaryPan,
            Some(d) => InputRoute::Tool(d.tool),
            None => active_tool.map_or(InputRoute::Navigation, InputRoute::Tool),
        };
        Snapshot {
            active_tool,
            input_route,
            lifecycle: self.lifecycle,
            revision: self.revision,
            target: self.targets.get(&context).copied().unwrap_or_default(),
            committed: self.document,
            draft: self.draft,
            busy: self.draft.is_some(),
            node: self.node,
            modified: self.node != self.saved,
            undo: self.cursor.checked_sub(1).map(|i| self.history[i].entry),
            redo: self.history.get(self.cursor).map(|c| c.entry),
        }
    }

    fn can_change_context(&self, context: ContextId) -> Result<(), Rejection> {
        self.lifecycle.ensure_ready()?;
        if self.draft.is_some_and(|d| d.owner == context) {
            return Err(Rejection::EditInProgress);
        }
        Ok(())
    }

    fn can_activate(&self, context: ContextId, tool: Option<Tool>) -> Result<(), Rejection> {
        self.can_change_context(context)?;
        if let Some(tool) = tool {
            self.tool_target(context, tool)?;
        }
        Ok(())
    }

    pub fn activate(&mut self, context: ContextId, tool: Option<Tool>) -> Result<(), Rejection> {
        self.can_activate(context, tool)?;
        let previous = match tool {
            Some(tool) => self.active_tools.insert(context, tool),
            None => self.active_tools.remove(&context),
        };
        if previous != tool {
            self.context_sequence += 1;
        }
        Ok(())
    }

    fn can_select(&self, context: ContextId, target: Target) -> Result<(), Rejection> {
        self.can_change_context(context)?;
        if target == Target::Gradient && self.document.mask.is_none() {
            return Err(Rejection::MissingGradient);
        }
        Ok(())
    }

    pub fn select(&mut self, context: ContextId, target: Target) -> Result<(), Rejection> {
        self.can_select(context, target)?;
        if self.targets.insert(context, target).unwrap_or_default() != target {
            self.context_sequence += 1;
        }
        Ok(())
    }

    fn install(&mut self, node: NodeId, doc: Document) {
        self.operations.invalidate_outputs(None, self.document, doc);
        self.node = node;
        if self.document.mask.is_some() && doc.mask.is_none() {
            self.targets.clear();
            self.active_tools.retain(|_, tool| !matches!(tool, Tool::MaskSlider | Tool::Gradient));
        }
        self.document = doc;
        self.revision += 1;
    }

    fn record(&mut self, author: ContextId, label: &'static str, after: Document) {
        if self.document == after {
            return;
        }
        let id = NodeId(self.revision + 1);
        let entry = Entry {
            id,
            author,
            label,
            levels_changed: self.document.levels != after.levels,
            mask_changed: self.document.mask != after.mask || self.document.layers != after.layers,
        };
        self.history.truncate(self.cursor);
        self.history.push_back(Change { entry, before: (self.node, self.document), after });
        if self.history.len() > MAX_HISTORY {
            self.history.pop_front();
        }
        self.cursor = self.history.len();
        self.install(id, after);
    }

    pub fn traverse(&mut self, context: ContextId, direction: Direction, revision: u64) -> Result<Snapshot, Rejection> {
        self.snapshot(context).history(direction, revision)?;
        let (node, doc) = match direction {
            Direction::Undo => {
                self.cursor -= 1;
                self.history[self.cursor].before
            }
            Direction::Redo => {
                let change = &self.history[self.cursor];
                self.cursor += 1;
                (change.entry.id, change.after)
            }
        };
        self.install(node, doc);
        Ok(self.snapshot(context))
    }

    /// Supply the node captured when the save began, even if editing continued.
    pub fn mark_saved(&mut self, written: NodeId) {
        if self.lifecycle != Lifecycle::Closed {
            self.saved = written;
        }
    }

    pub fn apply(&mut self, context: ContextId, command: Command) -> Result<Snapshot, Rejection> {
        self.batch(context, &[command]).map_err(|(_, error)| error)
    }

    /// All commands refer to the same starting snapshot. Errors include the zero-based index.
    pub fn batch(&mut self, context: ContextId, commands: &[Command]) -> Result<Snapshot, (usize, Rejection)> {
        self.apply_batch(context, commands.iter().copied())
    }

    fn prepare_batch(
        &self,
        context: ContextId,
        commands: impl ExactSizeIterator<Item = Command>,
    ) -> Result<Document, (usize, Rejection)> {
        self.lifecycle.ensure_ready().map_err(|e| (0, e))?;
        if commands.len() > MAX_BATCH {
            return Err((MAX_BATCH, Rejection::BatchTooLarge));
        }
        let before = self.snapshot(context);
        let mut next = self.document;
        for (index, command) in commands.enumerate() {
            before.stage(command, &mut next).map_err(|e| (index, e))?;
        }
        Ok(next)
    }

    fn apply_batch(
        &mut self,
        context: ContextId,
        commands: impl ExactSizeIterator<Item = Command>,
    ) -> Result<Snapshot, (usize, Rejection)> {
        let mut commands = commands.peekable();
        let label = if commands.len() == 1 {
            match commands.peek().unwrap().edit {
                Edit::Levels(_) => "Levels",
                Edit::Mask(_) => "Mask",
                _ => "Adjustment",
            }
        } else {
            "Batch"
        };
        let next = self.prepare_batch(context, commands)?;
        self.record(context, label, next);
        Ok(self.snapshot(context))
    }

    pub(crate) fn replace_levels(&mut self, owner: ContextId, levels: Levels) -> Result<(), Rejection> {
        self.lifecycle.ensure_ready()?;
        if self.draft.is_some() {
            return Err(Rejection::EditInProgress);
        }
        self.record(owner, "Levels", Document { levels, ..self.document });
        Ok(())
    }

    pub(crate) fn seed_masks(&mut self, masks: [Option<GradientMask>; crate::engine::gradient::MASK_SLOTS]) {
        assert_eq!(self.revision, 0);
        self.document.mask = None;
        self.document.layers = Default::default();
        let masks = masks.map(|entry| entry.filter(|mask| adjustments::validate_mask(*mask).is_ok()));
        self.document.layers.parked = masks;
        if let Some(i) = masks.iter().position(Option::is_some) {
            self.document.layers.selected = i;
            self.document.mask = self.document.layers.parked[i].take();
        }
    }

    pub(crate) fn select_mask(&mut self, owner: ContextId, index: usize) -> Result<(), Rejection> {
        self.can_change_context(owner)?;
        if self.draft.is_some() {
            return Err(Rejection::EditInProgress);
        }
        let mut doc = self.document;
        if doc.layers.ordered(doc.mask).get(index).is_none_or(Option::is_none) {
            return Err(Rejection::MissingGradient);
        }
        if doc.layers.selected != index {
            doc.focus_mask(index);
            // Invalidate stale commands without making selection an undo step or dirtying the file.
            self.install(self.node, doc);
        }
        Ok(())
    }

    pub(crate) fn add_mask(
        &mut self,
        owner: ContextId,
        shape: crate::engine::gradient::Shape,
    ) -> Result<(), Rejection> {
        self.lifecycle.ensure_ready()?;
        if self.draft.is_some() {
            return Err(Rejection::EditInProgress);
        }
        let mut doc = self.document;
        let i = doc.layers.ordered(doc.mask).iter().position(Option::is_none).ok_or(Rejection::GradientExists)?;
        doc.focus_mask(i);
        doc.edit(Target::Photo, Edit::Mask(MaskEdit::Create(shape)))?;
        self.record(owner, "Mask", doc);
        Ok(())
    }

    pub fn replace_mask(&mut self, owner: ContextId, mask: Option<GradientMask>) -> Result<(), Rejection> {
        self.lifecycle.ensure_ready()?;
        if self.draft.is_some() {
            return Err(Rejection::EditInProgress);
        }
        if let Some(mask) = mask {
            adjustments::validate_mask(mask)?;
        }
        let mut doc = self.document;
        if mask.is_none() && doc.mask.is_some() {
            doc.remove_mask()?;
        } else {
            doc.mask = mask;
        }
        self.record(owner, "Mask", doc);
        Ok(())
    }

    fn tool_target(&self, owner: ContextId, tool: Tool) -> Result<Target, Rejection> {
        let target = match tool {
            Tool::Basic(_) => self.snapshot(owner).target,
            Tool::Levels => Target::Photo,
            Tool::MaskSlider | Tool::Gradient => Target::Gradient,
        };
        if target == Target::Gradient && self.document.mask.is_none() {
            return Err(Rejection::MissingGradient);
        }
        Ok(target)
    }

    fn can_begin_active(&self, owner: ContextId, revision: u64, tool: Tool, target: Target) -> Result<(), Rejection> {
        let state = self.snapshot(owner);
        state.writable(revision)?;
        if state.active_tool != Some(tool) {
            return Err(Rejection::ToolChanged);
        }
        if self.tool_target(owner, tool)? != target {
            return Err(Rejection::TargetChanged);
        }
        Ok(())
    }

    pub fn begin_active(
        &mut self,
        owner: ContextId,
        revision: u64,
        tool: Tool,
        target: Target,
    ) -> Result<TransactionId, Rejection> {
        self.can_begin_active(owner, revision, tool, target)?;
        self.begin(owner, revision, tool)
    }

    pub fn begin(&mut self, owner: ContextId, revision: u64, tool: Tool) -> Result<TransactionId, Rejection> {
        self.snapshot(owner).writable(revision)?;
        let target = self.tool_target(owner, tool)?;
        self.operations.supersede_exact(owner);
        self.next_transaction += 1;
        let id = TransactionId(self.next_transaction);
        self.draft = Some(Draft { id, owner, target, tool, suspended: false, updates: 0, document: self.document });
        Ok(id)
    }

    fn owned(&mut self, owner: ContextId, id: TransactionId) -> Result<&mut Draft, Rejection> {
        self.draft.as_mut().filter(|d| d.owner == owner && d.id == id).ok_or(Rejection::WrongInteraction)
    }

    fn can_suspend(&self, owner: ContextId, id: TransactionId, suspended: bool) -> Result<(), Rejection> {
        let draft = self.draft.filter(|d| d.owner == owner && d.id == id).ok_or(Rejection::WrongInteraction)?;
        if !suspended && self.tool_target(owner, draft.tool)? != draft.target {
            return Err(Rejection::TargetChanged);
        }
        Ok(())
    }

    pub fn suspend(&mut self, owner: ContextId, id: TransactionId, suspended: bool) -> Result<(), Rejection> {
        self.can_suspend(owner, id, suspended)?;
        self.owned(owner, id)?.suspended = suspended;
        Ok(())
    }

    fn prepare_update(&self, owner: ContextId, id: TransactionId, value: Update) -> Result<Document, Rejection> {
        let draft = self.draft.filter(|d| d.owner == owner && d.id == id).ok_or(Rejection::WrongInteraction)?;
        if draft.suspended {
            return Err(Rejection::Suspended);
        }
        let mut doc = draft.document;
        match (draft.tool, value) {
            (Tool::Basic(field), Update::Value(v)) => doc.edit(draft.target, Edit::Set(field, v))?,
            (Tool::Levels, Update::Levels(levels)) => doc.levels = levels,
            (Tool::Levels, Update::Level(change)) => change.apply(&mut doc)?,
            (Tool::Gradient | Tool::MaskSlider, Update::Mask(mask)) => {
                adjustments::validate_mask(mask)?;
                doc.mask = Some(mask);
            }
            (Tool::Gradient | Tool::MaskSlider, Update::Gradient(change)) => {
                if matches!(change, MaskEdit::Create(_) | MaskEdit::Remove) {
                    return Err(Rejection::WrongInteraction);
                }
                change.apply(&mut doc)?;
            }
            _ => return Err(Rejection::WrongInteraction),
        }
        Ok(doc)
    }

    pub fn update(&mut self, owner: ContextId, id: TransactionId, value: Update) -> Result<(), Rejection> {
        let doc = self.prepare_update(owner, id, value)?;
        let draft = self.owned(owner, id)?;
        if doc != draft.document {
            let old = draft.document;
            draft.document = doc;
            draft.updates += 1;
            self.operations.invalidate_outputs(Some(owner), old, doc);
        }
        Ok(())
    }

    pub fn commit(&mut self, owner: ContextId, id: TransactionId) -> Result<(), Rejection> {
        let draft = *self.owned(owner, id)?;
        if draft.suspended {
            return Err(Rejection::Suspended);
        }
        self.operations.end_draft(id);
        self.draft = None;
        let label = match draft.tool {
            Tool::Basic(_) => "Adjustment",
            Tool::Levels => "Levels",
            Tool::Gradient | Tool::MaskSlider => "Mask",
        };
        self.record(owner, label, draft.document);
        Ok(())
    }

    pub fn cancel(&mut self, owner: ContextId, id: TransactionId) -> Result<(), Rejection> {
        self.owned(owner, id)?;
        self.operations.end_draft(id);
        self.draft = None;
        Ok(())
    }

    pub fn disconnect(&mut self, owner: ContextId) {
        if let Some(draft) = self.draft.filter(|d| d.owner == owner) {
            self.operations.end_draft(draft.id);
            self.draft = None;
        }
        self.operations.disconnect(owner);
        let tool = self.active_tools.remove(&owner);
        let target = self.targets.remove(&owner).unwrap_or_default();
        if tool.is_some() || target != Target::Photo {
            self.context_sequence += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Update {
    Level(LevelEdit),
    Gradient(MaskEdit),
    Value(i8),
    Levels(Levels),
    Mask(GradientMask),
}

#[cfg(test)]
mod tests;
