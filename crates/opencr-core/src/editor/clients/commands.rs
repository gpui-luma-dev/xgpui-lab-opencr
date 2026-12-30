use super::*;
use crate::editor::{LevelEdit, MaskEdit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    OwnView,
    Edit,
    Destination,
    EditAndDestination,
    Owner,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryPolicy {
    None,
    Record,
    Traverse,
    Proposal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub name: &'static str,
    pub arguments: &'static str,
    pub result: &'static str,
    pub permission: Permission,
    pub history: HistoryPolicy,
    pub asynchronous: bool,
    pub worker: Option<Worker>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    RequestResult(ResultVersion),
    SetView(ViewState),
    Select(Target),
    Activate(Option<Tool>),
    BeginActive { tool: Tool, target: Target },
    Suspend(TransactionId),
    Resume(TransactionId),
    Batch { target: Target, edits: Vec<Edit> },
    Levels(LevelEdit),
    Mask(MaskEdit),
    History(Direction),
    BeginLevels,
    BeginMask,
    UpdateLevels(TransactionId, LevelEdit),
    UpdateMask(TransactionId, MaskEdit),
    Begin { target: Target, field: Field },
    Update(TransactionId, i8),
    Renew(TransactionId),
    Commit(TransactionId),
    Cancel(TransactionId),
    ComputeEdit,
    Save(Destination),
    Export(Destination),
    CancelOperation(OperationId),
}

use HistoryPolicy::{Proposal, Record, Traverse};
use Permission::{Edit as Write, Destination as File, EditAndDestination, Owner};

const fn descriptor(
    name: &'static str,
    arguments: &'static str,
    permission: Permission,
    history: HistoryPolicy,
    result: &'static str,
    worker: Option<Worker>,
) -> Descriptor {
    Descriptor { name, arguments, permission, history, result, asynchronous: worker.is_some(), worker }
}

const SET_VIEW: Descriptor = descriptor(
    "view.set",
    "view state with base view revision",
    Permission::OwnView,
    HistoryPolicy::None,
    "receipt",
    None,
);
const ACTIVATE: Descriptor = descriptor("tool.activate", "tool or none", Write, HistoryPolicy::None, "receipt", None);
const BEGIN_ACTIVE: Descriptor =
    descriptor("tool.begin", "active tool, resolved target", Write, HistoryPolicy::None, "transaction", None);
const SUSPEND: Descriptor = descriptor("draft.suspend", "transaction", Write, HistoryPolicy::None, "receipt", None);
const RESUME: Descriptor = descriptor("draft.resume", "transaction", Write, HistoryPolicy::None, "receipt", None);
const SELECT: Descriptor = descriptor("target.select", "target", Write, HistoryPolicy::None, "receipt", None);
const BATCH: Descriptor = descriptor(
    "basic.batch",
    "selected target, edits[1..256] (basic fields -100..100 %, resets, Levels or mask edits)",
    Write,
    Record,
    "receipt",
    None,
);
const LEVELS: Descriptor =
    descriptor("levels.edit", "move handle to 0..1 or reset handles", Write, Record, "receipt", None);
const MASK: Descriptor = descriptor(
    "mask.edit",
    "create or reshape linear/radial, exposure -5..5 EV, invert, rotation -180..180, feather 0..1 or remove",
    Write,
    Record,
    "receipt",
    None,
);
const BEGIN_LEVELS: Descriptor = descriptor("levels.begin", "", Write, HistoryPolicy::None, "transaction", None);
const BEGIN_MASK: Descriptor = descriptor("mask.begin", "", Write, HistoryPolicy::None, "transaction", None);
const UPDATE_LEVELS: Descriptor =
    descriptor("levels.update", "transaction, move handle or reset", Write, HistoryPolicy::None, "receipt", None);
const UPDATE_MASK: Descriptor = descriptor(
    "mask.update",
    "transaction, reshape, exposure, invert, rotation or feather",
    Write,
    HistoryPolicy::None,
    "receipt",
    None,
);
const UNDO: Descriptor = descriptor("history.undo", "", Write, Traverse, "receipt", None);
const REDO: Descriptor = descriptor("history.redo", "", Write, Traverse, "receipt", None);
const BEGIN: Descriptor = descriptor("draft.begin", "target, field", Write, HistoryPolicy::None, "transaction", None);
const UPDATE: Descriptor =
    descriptor("draft.update", "transaction, value -100..100 %", Write, HistoryPolicy::None, "receipt", None);
const RENEW: Descriptor = descriptor("draft.renew", "transaction", Write, HistoryPolicy::None, "receipt", None);
const COMMIT: Descriptor = descriptor("draft.commit", "transaction", Write, Record, "receipt", None);
const CANCEL: Descriptor = descriptor("draft.cancel", "transaction", Write, HistoryPolicy::None, "receipt", None);
const HISTOGRAM: Descriptor = descriptor(
    "result.histogram",
    "exact document, view and draft version",
    Permission::OwnView,
    HistoryPolicy::None,
    "result key",
    Some(Worker::Histogram),
);
const PREVIEW: Descriptor = descriptor(
    "result.preview",
    "exact document, view and draft version with nonempty extent up to 4194304 pixels",
    Permission::OwnView,
    HistoryPolicy::None,
    "result key",
    Some(Worker::Preview),
);
const COMPUTE: Descriptor = descriptor("basic.compute", "", Write, Proposal, "operation", Some(Worker::ComputeEdit));
const SAVE: Descriptor = descriptor(
    "document.save",
    "destination",
    EditAndDestination,
    HistoryPolicy::None,
    "operation",
    Some(Worker::Save),
);
const EXPORT: Descriptor =
    descriptor("document.export", "destination", File, HistoryPolicy::None, "operation", Some(Worker::Export));
const STOP: Descriptor = descriptor("operation.cancel", "operation", Owner, HistoryPolicy::None, "receipt", None);

impl Action {
    pub fn descriptor(&self) -> Descriptor {
        match self {
            Self::RequestResult(version) => match version.output {
                Output::Preview => PREVIEW,
                Output::Histogram => HISTOGRAM,
            },
            Self::SetView(_) => SET_VIEW,
            Self::Select(_) => SELECT,
            Self::Activate(_) => ACTIVATE,
            Self::BeginActive { .. } => BEGIN_ACTIVE,
            Self::Suspend(_) => SUSPEND,
            Self::Resume(_) => RESUME,
            Self::Batch { .. } => BATCH,
            Self::Levels(_) => LEVELS,
            Self::Mask(_) => MASK,
            Self::BeginLevels => BEGIN_LEVELS,
            Self::BeginMask => BEGIN_MASK,
            Self::UpdateLevels(..) => UPDATE_LEVELS,
            Self::UpdateMask(..) => UPDATE_MASK,
            Self::History(Direction::Undo) => UNDO,
            Self::History(Direction::Redo) => REDO,
            Self::Begin { .. } => BEGIN,
            Self::Update(..) => UPDATE,
            Self::Renew(_) => RENEW,
            Self::Commit(_) => COMMIT,
            Self::Cancel(_) => CANCEL,
            Self::ComputeEdit => COMPUTE,
            Self::Save(_) => SAVE,
            Self::Export(_) => EXPORT,
            Self::CancelOperation(_) => STOP,
        }
    }

    // A failed batch may have stopped before a malformed float later in
    // the payload. Keep NaNs out of the replay cache without changing which
    // command failed first.
    fn valid_payload(&self) -> bool {
        match self {
            Self::Levels(edit) | Self::UpdateLevels(_, edit) => edit.validate().is_ok(),
            Self::Mask(edit) | Self::UpdateMask(_, edit) => edit.validate().is_ok(),
            Self::Batch { edits, .. } => edits.iter().all(|edit| match edit {
                Edit::Levels(change) => change.validate().is_ok(),
                Edit::Mask(change) => change.validate().is_ok(),
                _ => true,
            }),
            _ => true,
        }
    }

    fn work(&self) -> Option<Work> {
        match self {
            Self::RequestResult(version) => Some(version.output.work()),
            Self::ComputeEdit => Some(Work::ComputeEdit),
            Self::Save(dest) => Some(Work::Save(*dest)),
            Self::Export(dest) => Some(Work::Export(*dest)),
            _ => None,
        }
    }
}

impl Grants {
    fn allows(&self, permission: Permission) -> bool {
        match permission {
            Write => self.edit,
            File => !self.destinations.is_empty(),
            EditAndDestination => self.edit && !self.destinations.is_empty(),
            Permission::OwnView | Owner => true,
        }
    }
}

fn commands(revision: u64, target: Target, edits: &[Edit]) -> impl ExactSizeIterator<Item = Command> {
    edits.iter().map(move |&edit| Command { target, revision, edit })
}

enum RequestStatus {
    New(Option<Destination>),
    Replay(Result<Receipt, Error>),
}

impl Client<'_> {
    pub fn describe(&self) -> Vec<Descriptor> {
        if self.host.session.lifecycle != Lifecycle::Ready {
            return Vec::new();
        }
        [
            SET_VIEW,
            SELECT,
            ACTIVATE,
            BEGIN_ACTIVE,
            SUSPEND,
            RESUME,
            BATCH,
            LEVELS,
            MASK,
            BEGIN_LEVELS,
            BEGIN_MASK,
            UPDATE_LEVELS,
            UPDATE_MASK,
            UNDO,
            REDO,
            BEGIN,
            UPDATE,
            RENEW,
            COMMIT,
            CANCEL,
            PREVIEW,
            HISTOGRAM,
            COMPUTE,
            SAVE,
            EXPORT,
            STOP,
        ]
        .into_iter()
        .filter(|d| self.account().grants.allows(d.permission))
        .filter(|d| d.worker.is_none_or(|kind| self.host.worker(kind).is_ok()))
        .collect()
    }

    /// Local scripts get a fresh ID and the revision from this transition.
    pub fn run(&mut self, action: Action) -> Result<Receipt, Error> {
        let id = match self.account().replies.back() {
            Some(last) => last.request.id.0.checked_add(1).ok_or(Error::Limit)?,
            None => 1,
        };
        self.execute(self.query().command(CommandId(id), action))
    }

    // Recheck current grants before returning any cached result, including on reconnect.
    fn authorize(&self, request: &Envelope) -> Result<RequestStatus, Error> {
        if request.version != VERSION {
            return Err(Error::UnsupportedVersion);
        }
        if request.session != self.host.id {
            return Err(Error::WrongSession);
        }
        if request.context != self.context {
            return Err(Error::RetryExpired);
        }
        let account = self.account();
        if !account.grants.allows(request.action.descriptor().permission) {
            return Err(Error::Denied);
        }
        if matches!(&request.action, Action::Batch { edits, .. } if edits.len() > MAX_BATCH) {
            return Err(Rejection::BatchTooLarge.into());
        }
        if let Action::SetView(view) = request.action {
            view.validate()?;
        }
        let cached = account.replies.iter().find(|reply| reply.request.id == request.id);
        let destination = match (&request.action, cached) {
            // An exact match in this account already established operation ownership.
            (Action::CancelOperation(_), Some(reply)) if reply.request == *request => reply.destination,
            (Action::CancelOperation(id), _) => self.operation(*id)?.work.destination(),
            (Action::Export(d) | Action::Save(d), _) => Some(*d),
            _ => None,
        };
        if destination.is_some_and(|d| !account.grants.destinations.contains(&d)) {
            return Err(Error::Denied);
        }
        if let Some(reply) = cached {
            return if reply.request == *request {
                Ok(RequestStatus::Replay(reply.result))
            } else {
                Err(Error::IdReused)
            };
        }
        if account.replies.back().is_some_and(|last| last.request.id >= request.id) {
            return Err(Error::RetryExpired);
        }
        Ok(RequestStatus::New(destination))
    }

    fn validate(&self, request: &Envelope) -> Result<(), Error> {
        let session = &self.host.session;
        session.lifecycle.ensure_ready()?;
        if let Action::SetView(view) = request.action {
            return Ok(session.can_set_view(self.context, view)?);
        }
        let state = session.snapshot(self.context);
        if request.revision != state.revision {
            return Err(Rejection::StaleRevision.into());
        }
        match &request.action {
            Action::Activate(tool) => session.can_activate(self.context, *tool)?,
            Action::BeginActive { tool, target } => {
                session.can_begin_active(self.context, request.revision, *tool, *target)?
            }
            Action::Suspend(id) => session.can_suspend(self.context, *id, true)?,
            Action::Resume(id) => session.can_suspend(self.context, *id, false)?,
            Action::Select(target) => session.can_select(self.context, *target)?,
            Action::History(direction) => {
                state.history(*direction, request.revision)?;
            }
            Action::Batch { target, edits } => {
                if edits.is_empty() {
                    return Err(Error::EmptyBatch);
                }
                session
                    .prepare_batch(self.context, commands(request.revision, *target, edits))
                    .map_err(|(i, reason)| Error::Batch(i, reason))?;
            }
            Action::Renew(id) | Action::Commit(id) | Action::Cancel(id) => {
                let draft = state
                    .draft
                    .filter(|d| d.owner == self.context && d.id == *id)
                    .ok_or(Rejection::WrongInteraction)?;
                if draft.suspended && matches!(request.action, Action::Commit(_)) {
                    return Err(Rejection::Suspended.into());
                }
            }
            Action::Levels(edit) => state.available(state.command(Edit::Levels(*edit)))?,
            Action::Mask(edit) => state.available(state.command(Edit::Mask(*edit)))?,
            Action::Begin { target, .. } => {
                state.writable(request.revision)?;
                if *target != state.target {
                    return Err(Rejection::TargetChanged.into());
                }
            }
            Action::BeginLevels => state.writable(request.revision)?,
            Action::BeginMask => {
                state.writable(request.revision)?;
                session.tool_target(self.context, Tool::Gradient)?;
            }
            Action::Update(id, value) => {
                session.prepare_update(self.context, *id, Update::Value(*value))?;
            }
            Action::UpdateLevels(id, edit) => {
                session.prepare_update(self.context, *id, Update::Level(*edit))?;
            }
            Action::UpdateMask(id, edit) => {
                session.prepare_update(self.context, *id, Update::Gradient(*edit))?;
            }
            Action::CancelOperation(id) => session.can_cancel_operation(self.context, *id)?,
            action => {
                let kind = action.descriptor().worker.expect("operation command");
                let worker = self.host.worker(kind)?;
                if let Action::RequestResult(version) = action {
                    version.check(self.connection.session, self.context)?;
                    if !version.is_current(session, self.context) {
                        return Err(Error::Superseded);
                    }
                    if version.output == Output::Preview {
                        let [w, h] = session.view(self.context).extent;
                        if !(1..=operations::MAX_PREVIEW_PIXELS).contains(&(u64::from(w) * u64::from(h))) {
                            return Err(Rejection::OutOfRange.into());
                        }
                    }
                }
                if worker.is_full() {
                    return Err(operations::Error::QueueFull.into());
                }
                let work = action.work().expect("operation command");
                session.can_request(self.context, work, work.interactive())?;
            }
        }
        Ok(())
    }

    pub fn can_execute(&self, request: &Envelope) -> Result<(), Error> {
        if let RequestStatus::Replay(reply) = self.authorize(request)? {
            return reply.map(|_| ());
        }
        self.validate(request)
    }

    pub fn execute(&mut self, request: Envelope) -> Result<Receipt, Error> {
        let destination = match self.authorize(&request)? {
            RequestStatus::Replay(reply) => return reply,
            RequestStatus::New(destination) => destination,
        };
        let result = self.validate(&request).and_then(|()| self.apply(&request));
        if result.is_err() && !request.action.valid_payload() {
            return result;
        }
        let replies = &mut self.host.accounts.get_mut(&self.connection.client).unwrap().replies;
        if replies.len() == RETRY_WINDOW {
            replies.pop_front();
        }
        replies.push_back(CachedReply { request, result, destination });
        result
    }

    fn apply(&mut self, request: &Envelope) -> Result<Receipt, Error> {
        let owner = self.context;
        let worker = request.action.descriptor().worker.map(|kind| self.host.worker(kind).cloned()).transpose()?;
        let mut transaction = None;
        let mut operation = None;
        self.host.change(Some((owner, request.id)), |s| -> Result<(), Error> {
            match &request.action {
                Action::SetView(view) => s.set_view(owner, *view)?,
                Action::Activate(tool) => s.activate(owner, *tool)?,
                Action::BeginActive { tool, target } => {
                    transaction = Some(s.begin_active(owner, request.revision, *tool, *target)?)
                }
                Action::Suspend(id) => s.suspend(owner, *id, true)?,
                Action::Resume(id) => s.suspend(owner, *id, false)?,
                Action::Select(target) => s.select(owner, *target)?,
                Action::Batch { target, edits } => {
                    s.apply_batch(owner, commands(request.revision, *target, edits))
                        .map_err(|(i, reason)| Error::Batch(i, reason))?;
                }
                Action::History(direction) => {
                    s.traverse(owner, *direction, request.revision)?;
                }
                Action::Renew(id) => transaction = Some(*id),
                Action::Commit(id) => s.commit(owner, *id)?,
                Action::Cancel(id) => s.cancel(owner, *id)?,
                Action::Levels(edit) => {
                    s.apply(owner, s.snapshot(owner).command(Edit::Levels(*edit)))?;
                }
                Action::Mask(edit) => {
                    s.apply(owner, s.snapshot(owner).command(Edit::Mask(*edit)))?;
                }
                Action::Begin { field, .. } => {
                    transaction = Some(s.begin(owner, request.revision, Tool::Basic(*field))?)
                }
                Action::BeginLevels => transaction = Some(s.begin(owner, request.revision, Tool::Levels)?),
                Action::BeginMask => transaction = Some(s.begin(owner, request.revision, Tool::Gradient)?),
                Action::Update(id, value) => s.update(owner, *id, Update::Value(*value))?,
                Action::UpdateLevels(id, edit) => s.update(owner, *id, Update::Level(*edit))?,
                Action::UpdateMask(id, edit) => s.update(owner, *id, Update::Gradient(*edit))?,
                Action::CancelOperation(id) => s.cancel_operation(owner, *id)?,
                action => {
                    let work = action.work().expect("operation command");
                    let id = s.enqueue(owner, work, work.interactive())?;
                    let job = s.dispatch(id).expect("newly queued operation");
                    // The receiver can close between validation and handoff.
                    if worker.expect("validated worker").try_send(job).is_err() {
                        s.complete(job.attempt, operations::Completion::Failed(operations::Failure::Dispatch));
                    }
                    operation = Some(id);
                }
            }
            Ok(())
        })?;
        if let Some(id) = transaction {
            self.host.lease = Some(Lease { owner, id, deadline: self.host.now.saturating_add(LEASE) });
        } else if matches!(request.action, Action::Commit(_) | Action::Cancel(_)) {
            self.host.lease = None;
        }
        let state = self.query();
        Ok(Receipt {
            result: match request.action {
                Action::RequestResult(version) => Some(ResultKey { version, operation: operation.unwrap() }),
                _ => None,
            },
            session: state.session,
            id: request.id,
            revision: state.snapshot.revision,
            sequence: state.sequence,
            node: state.snapshot.node,
            view_revision: state.view_state.revision,
            transaction,
            operation,
        })
    }
}
