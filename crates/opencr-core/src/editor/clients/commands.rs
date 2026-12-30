use super::*;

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
    SetView(ViewState),
    Select(Target),
    Batch { target: Target, edits: Vec<Edit> },
    History(Direction),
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
const SELECT: Descriptor = descriptor("target.select", "target", Write, HistoryPolicy::None, "receipt", None);
const BATCH: Descriptor = descriptor(
    "basic.batch",
    "target, edits[1..256] (set field -100..100 %, reset brightness or contrast)",
    Write,
    Record,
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
            Self::SetView(_) => SET_VIEW,
            Self::Select(_) => SELECT,
            Self::Batch { .. } => BATCH,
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

    fn work(&self) -> Option<Work> {
        match self {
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
        [
            SET_VIEW, SELECT, BATCH, UNDO, REDO, BEGIN, UPDATE, RENEW, COMMIT, CANCEL, COMPUTE, SAVE, EXPORT, STOP,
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
        let account = self.account();
        if !account.grants.allows(request.action.descriptor().permission) {
            return Err(Error::Denied);
        }
        if matches!(&request.action, Action::Batch { edits, .. } if edits.len() > MAX_BATCH) {
            return Err(Rejection::BatchTooLarge.into());
        }
        // Never cache a malformed floating point payload (NaN is not reflexive).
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
        if let Action::SetView(view) = request.action {
            return Ok(session.can_set_view(self.context, view)?);
        }
        let state = session.snapshot(self.context);
        if request.revision != state.revision {
            return Err(Rejection::StaleRevision.into());
        }
        match &request.action {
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
            Action::Begin { target, .. } => {
                state.writable(request.revision)?;
                if *target != state.target {
                    return Err(Rejection::TargetChanged.into());
                }
            }
            Action::Update(id, _) | Action::Renew(id) | Action::Commit(id) | Action::Cancel(id) => {
                let draft = state
                    .draft
                    .filter(|d| d.owner == self.context && d.id == *id)
                    .ok_or(Rejection::WrongInteraction)?;
                if draft.suspended && matches!(request.action, Action::Update(..) | Action::Commit(_)) {
                    return Err(Rejection::Suspended.into());
                }
                if let Action::Update(_, value) = request.action
                    && !(-100..=100).contains(&value)
                {
                    return Err(Rejection::OutOfRange.into());
                }
            }
            Action::CancelOperation(id) => session.can_cancel_operation(self.context, *id)?,
            action => {
                let kind = action.descriptor().worker.expect("operation command");
                if self.host.worker(kind)?.is_full() {
                    return Err(operations::Error::QueueFull.into());
                }
                session.can_request(self.context, action.work().expect("operation command"))?;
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
                Action::Select(target) => s.select(owner, *target)?,
                Action::Batch { target, edits } => {
                    s.apply_batch(owner, commands(request.revision, *target, edits))
                        .map_err(|(i, reason)| Error::Batch(i, reason))?;
                }
                Action::History(direction) => {
                    s.traverse(owner, *direction, request.revision)?;
                }
                Action::Begin { field, .. } => {
                    transaction = Some(s.begin(owner, request.revision, Tool::Basic(*field))?)
                }
                Action::Update(id, value) => s.update(owner, *id, Update::Value(*value))?,
                Action::Renew(id) => transaction = Some(*id),
                Action::Commit(id) => s.commit(owner, *id)?,
                Action::Cancel(id) => s.cancel(owner, *id)?,
                Action::CancelOperation(id) => s.cancel_operation(owner, *id)?,
                action => {
                    let id = s.request(owner, action.work().expect("operation command"))?;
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
