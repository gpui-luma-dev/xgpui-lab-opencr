use super::*;
use operations::{Outcome, Status};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

const MAX_WATCHES: usize = 128;
const CAPACITY: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Result(Output),
    View,
    Document,
    Operation(OperationId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitFor {
    Result(ResultKey),
    /// An exact revision. Passing it ends the wait with Superseded.
    Revision(u64),
    Idle,
    Operation(OperationId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaitResult {
    pub result: Option<ResultKey>,
    pub sequence: u64,
    pub revision: u64,
    pub outcome: Option<Outcome>,
}

pub type Waiter = Receiver<Result<WaitResult, Error>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Subscription(u64, u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observation {
    pub availability: Option<Availability>,
    pub view: View,
    pub operation: Option<Operation>,
    pub subscription: Subscription,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub output: Option<Output>,
    pub lifecycle: Lifecycle,
    pub view_revision: Option<u64>,
    pub sequence: u64,
    pub revision: u64,
    pub command: Option<CommandId>,
    pub transaction: Option<TransactionId>,
    pub operation: Option<(OperationId, Status, u8)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stamp {
    Result {
        output: Output,
        revision: u64,
        view: u64,
        draft: Option<(TransactionId, u64)>,
        requested: Option<(OperationId, Status, u8)>,
        available: Option<OperationId>,
    },
    View(u64),
    Document {
        lifecycle: Lifecycle,
        revision: u64,
        modified: bool,
        target: Target,
        active_tool: Option<Tool>,
        busy: bool,
        draft: Option<(TransactionId, u64, bool)>,
    },
    Operation(OperationId, Status, u8),
}

impl Stamp {
    fn read(session: &Session, owner: ContextId, filter: Filter) -> Result<Self, Error> {
        match filter {
            Filter::Result(output) => Ok(Self::Result {
                output,
                revision: session.revision,
                view: session.view(owner).revision,
                draft: session.draft.filter(|d| d.owner == owner).map(|d| (d.id, d.updates)),
                requested: session.latest_result_request(owner, output).map(|op| (op.id, op.status, op.progress)),
                available: session.available_result(owner, output).map(|op| op.id),
            }),
            Filter::View => Ok(Self::View(session.view(owner).revision)),
            Filter::Document => {
                let state = session.snapshot(owner);
                Ok(Self::Document {
                    lifecycle: state.lifecycle,
                    revision: state.revision,
                    modified: state.modified,
                    target: state.target,
                    active_tool: state.active_tool,
                    busy: state.draft.is_some(),
                    draft: state.draft.filter(|d| d.owner == owner).map(|d| (d.id, d.updates, d.suspended)),
                })
            }
            Filter::Operation(id) => {
                let op = session.operation(id).filter(|op| op.owner == owner).ok_or(Error::ResyncRequired)?;
                Ok(Self::Operation(id, op.status, op.progress))
            }
        }
    }
}

struct Stream {
    owner: ContextId,
    filter: Filter,
    last: Stamp,
    queue: VecDeque<Event>,
}

impl Stream {
    fn push(&mut self, session: &Session, sequence: u64, command: Option<(ContextId, CommandId)>) -> bool {
        let Ok(next) = Stamp::read(session, self.owner, self.filter) else {
            return false;
        };
        if self.last == next {
            return true;
        }
        let mut event = Event {
            output: None,
            lifecycle: session.lifecycle,
            view_revision: None,
            sequence,
            revision: session.revision,
            transaction: None,
            operation: None,
            command: command.filter(|(owner, _)| *owner == self.owner).map(|(_, id)| id),
        };
        let replace = match next {
            Stamp::Result { output, view, draft, requested, .. } => {
                event.output = Some(output);
                event.operation = requested;
                event.view_revision = Some(view);
                event.transaction = draft.map(|d| d.0);
                !self.queue.is_empty()
            }
            Stamp::View(revision) => {
                event.view_revision = Some(revision);
                !self.queue.is_empty()
            }
            Stamp::Document { draft, .. } => {
                event.transaction = draft.map(|(id, ..)| id);
                draft.is_some() && self.queue.back().is_some_and(|e| e.transaction == event.transaction)
            }
            Stamp::Operation(id, status, progress) => {
                event.operation = Some((id, status, progress));
                status == Status::Running
                    && self.queue.back().is_some_and(|e| matches!(e.operation, Some((_, Status::Running, _))))
            }
        };
        self.last = next;
        if replace {
            self.queue.pop_back();
        }
        if self.queue.len() == CAPACITY {
            return false;
        }
        self.queue.push_back(event);
        true
    }
}

struct Pending {
    owner: ContextId,
    condition: WaitFor,
    deadline: Duration,
    reply: SyncSender<Result<WaitResult, Error>>,
}

impl Pending {
    fn check(&self, session: &Session, sequence: u64) -> bool {
        let revision = session.revision;
        let result = |outcome| Ok(WaitResult { result: None, sequence, revision, outcome });
        let answer = match self.condition {
            WaitFor::Result(key) => {
                let v = key.version;
                let current = v.is_current(session, self.owner);
                match session.operation(key.operation).map(|op| op.status) {
                    None => Err(Error::ResyncRequired),
                    Some(Status::Finished(Outcome::Superseded)) => Err(Error::Superseded),
                    Some(Status::Finished(outcome @ Outcome::Succeeded { .. })) => {
                        if !current {
                            Err(Error::Superseded)
                        } else if session.result_data(self.owner, key.operation).is_none() {
                            Err(Error::ResyncRequired)
                        } else {
                            Ok(WaitResult { result: Some(key), sequence, revision, outcome: Some(outcome) })
                        }
                    }
                    Some(Status::Finished(outcome)) => result(Some(outcome)),
                    _ if !current => Err(Error::Superseded),
                    _ => return false,
                }
            }
            WaitFor::Idle | WaitFor::Revision(_) if session.lifecycle != Lifecycle::Ready => Err(Error::Disconnected),
            WaitFor::Revision(r) if revision > r => Err(Error::Superseded),
            WaitFor::Revision(r) if revision == r => result(None),
            WaitFor::Idle if session.draft.is_none() => result(None),
            WaitFor::Operation(id) => match session.operation(id).map(|op| op.status) {
                Some(Status::Finished(outcome)) => result(Some(outcome)),
                None => Err(Error::ResyncRequired),
                _ => return false,
            },
            _ => return false,
        };
        let _ = self.reply.try_send(answer);
        true
    }
}

#[derive(Default)]
pub(super) struct Observers {
    next: u64,
    streams: BTreeMap<Subscription, Stream>,
    pending: Vec<Pending>,
}

impl Drop for Observers {
    fn drop(&mut self) {
        for wait in &self.pending {
            let _ = wait.reply.try_send(Err(Error::Disconnected));
        }
    }
}

impl Observers {
    pub(super) fn publish(&mut self, session: &Session, sequence: u64, command: Option<(ContextId, CommandId)>) {
        // Dropping an overflowed queue makes every later poll require a fresh observation.
        self.streams.retain(|_, stream| stream.push(session, sequence, command));
        self.pending.retain(|wait| !wait.check(session, sequence));
    }

    pub(super) fn deadline(&self) -> Option<Duration> {
        self.pending.iter().map(|wait| wait.deadline).min()
    }

    pub(super) fn expire(&mut self, now: Duration) {
        self.pending.retain(|wait| {
            if wait.deadline > now {
                return true;
            }
            let _ = wait.reply.try_send(Err(Error::Timeout));
            false
        });
    }

    pub(super) fn disconnect(&mut self, owner: ContextId) {
        self.streams.retain(|_, stream| stream.owner != owner);
        self.pending.retain(|wait| {
            if wait.owner != owner {
                return true;
            }
            let _ = wait.reply.try_send(Err(Error::Disconnected));
            false
        });
    }
}

impl Client<'_> {
    /// The snapshot and the subscription share one serialized boundary.
    pub fn observe(&mut self, filter: Filter) -> Result<Observation, Error> {
        self.host.session.lifecycle.ensure_ready()?;
        let operation = match filter {
            Filter::Document | Filter::View | Filter::Result(_) => None,
            Filter::Operation(id) => Some(self.operation(id)?),
        };
        let view = self.query();
        let last = Stamp::read(&self.host.session, self.context, filter)?;
        let observers = &mut self.host.observers;
        if observers.streams.len() >= MAX_WATCHES {
            return Err(Error::Limit);
        }
        observers.next += 1;
        let subscription = Subscription(self.host.id.0, observers.next);
        observers
            .streams
            .insert(subscription, Stream { owner: self.context, filter, last, queue: VecDeque::new() });
        let availability = if let Filter::Result(kind) = filter {
            Some(self.availability(kind))
        } else {
            None
        };
        Ok(Observation { view, operation, subscription, availability })
    }

    pub fn poll(&mut self, id: Subscription) -> Result<Option<Event>, Error> {
        let stream = self
            .host
            .observers
            .streams
            .get_mut(&id)
            .filter(|s| s.owner == self.context)
            .ok_or(Error::ResyncRequired)?;
        Ok(stream.queue.pop_front())
    }

    pub fn unsubscribe(&mut self, id: Subscription) {
        let streams = &mut self.host.observers.streams;
        if streams.get(&id).is_some_and(|s| s.owner == self.context) {
            streams.remove(&id);
        }
    }

    /// One-shot result. Receive outside the host's transition loop. The host
    /// advances deadlines even when workers are idle. Timeouts never cancel work.
    pub fn wait(&mut self, condition: WaitFor, timeout: Duration) -> Result<Waiter, Error> {
        if let WaitFor::Result(key) = condition {
            self.check_key(key)?;
        }
        if let WaitFor::Operation(id) = condition {
            self.operation(id)?;
        }
        let (reply, receiver) = sync_channel(1);
        let wait = Pending { owner: self.context, condition, deadline: self.host.now.saturating_add(timeout), reply };
        if !wait.check(&self.host.session, self.host.sequence) {
            if timeout.is_zero() {
                return Err(Error::Timeout);
            }
            if self.host.observers.pending.len() >= MAX_WATCHES {
                return Err(Error::Limit);
            }
            self.host.observers.pending.push(wait);
        }
        Ok(receiver)
    }
}
