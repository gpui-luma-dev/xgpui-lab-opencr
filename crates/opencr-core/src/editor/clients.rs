//! Transport-independent host for one document. Only the trusted embedding owns
//! Host. Give scripts and authenticated adapters a scoped Client, never a Session.
use super::view::ViewState;
use super::{
    Lifecycle, ClosePolicy, Command, ContextId, Direction, Edit, Entry, Field, NodeId, Rejection, Session, Snapshot,
    Target, Tool, TransactionId, Update, MAX_BATCH,
};
use super::operations::{self, Destination, Operation, OperationId, Work};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

mod commands;
mod results;
pub use results::{Availability, Output, ResultData, ResultKey, ResultVersion};
mod observe;
pub use commands::{Action, Descriptor, Permission, HistoryPolicy};
pub use observe::{Event, Filter, Observation, Subscription, WaitFor, WaitResult, Waiter};

pub const VERSION: u16 = 2;
/// Retained in disconnect order. File owners enter this queue after their last write settles.
pub const MAX_DISCONNECTED: usize = 64;
/// IDs increase per authenticated client. Older IDs are rejected after eviction.
pub const RETRY_WINDOW: usize = 64;
pub const LEASE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClientId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CommandId(pub u64);

/// An authenticated connection grants read access to this document. Reconnecting
/// invalidates the old connection, subscriptions and interactive lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Connection {
    session: SessionId,
    client: ClientId,
    generation: u64,
}

#[derive(Default, Clone, Debug)]
pub struct Grants {
    pub edit: bool,
    pub destinations: Vec<Destination>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    /// A replay guard, never a source of authority. Obtain from View::command.
    pub context: ContextId,
    pub version: u16,
    pub session: SessionId,
    pub id: CommandId,
    pub revision: u64,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub result: Option<ResultKey>,
    pub session: SessionId,
    pub id: CommandId,
    pub revision: u64,
    pub sequence: u64,
    pub node: NodeId,
    pub view_revision: u64,
    pub transaction: Option<TransactionId>,
    pub operation: Option<OperationId>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub context: ContextId,
    pub session: SessionId,
    pub sequence: u64,
    pub snapshot: Snapshot,
    pub view_state: ViewState,
    /// Other clients' draft contents are private, but the writer blocks edits.
    pub busy: bool,
}

impl View {
    pub fn command(&self, id: CommandId, action: Action) -> Envelope {
        Envelope {
            context: self.context,
            version: VERSION,
            session: self.session,
            id,
            revision: self.snapshot.revision,
            action,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Disconnected,
    Denied,
    WrongSession,
    UnsupportedVersion,
    WorkerUnavailable(Worker),
    IdReused,
    EmptyBatch,
    RetryExpired,
    Rejected(Rejection),
    Batch(usize, Rejection),
    Operation(operations::Error),
    ResyncRequired,
    Limit,
    Timeout,
    Superseded,
}

impl From<Rejection> for Error {
    fn from(reason: Rejection) -> Self {
        Self::Rejected(reason)
    }
}

impl From<operations::Error> for Error {
    fn from(reason: operations::Error) -> Self {
        Self::Operation(reason)
    }
}

struct CachedReply {
    request: Envelope,
    result: Result<Receipt, Error>,
    // The operation may be evicted before this account's retry window expires.
    destination: Option<Destination>,
}

struct Account {
    context: ContextId,
    connection: Option<Connection>,
    grants: Grants,
    replies: VecDeque<CachedReply>,
}

struct Lease {
    owner: ContextId,
    id: TransactionId,
    deadline: Duration,
}

/// Background command implementations supplied by the embedding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Worker {
    Histogram,
    Preview,
    ComputeEdit,
    Save,
    Export,
}

pub struct Host {
    workers: BTreeMap<Worker, async_channel::Sender<operations::Job>>,
    id: SessionId,
    session: Session,
    sequence: u64,
    generation: u64,
    accounts: BTreeMap<ClientId, Account>,
    disconnected: VecDeque<ClientId>,
    // At most MAX_BACKGROUND file owners can be awaiting completion.
    writing: BTreeMap<ContextId, ClientId>,
    now: Duration,
    lease: Option<Lease>,
    observers: observe::Observers,
}

impl Default for Host {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            workers: BTreeMap::new(),
            id: SessionId(NEXT.fetch_add(1, Ordering::Relaxed)),
            session: Session::default(),
            sequence: 0,
            generation: 0,
            accounts: BTreeMap::new(),
            disconnected: VecDeque::new(),
            writing: BTreeMap::new(),
            now: Duration::ZERO,
            lease: None,
            observers: Default::default(),
        }
    }
}

impl Host {
    /// Register a bounded, nonblocking route to a worker. Clone the receiver
    /// for a pool. Drain accepted jobs before shutdown and return completions
    /// through transition. Dropping all receivers disables new requests.
    #[must_use]
    pub fn register_worker(&mut self, worker: Worker) -> async_channel::Receiver<operations::Job> {
        let (tx, rx) = async_channel::bounded(operations::MAX_BACKGROUND);
        self.workers.insert(worker, tx);
        rx
    }

    fn worker(&self, kind: Worker) -> Result<&async_channel::Sender<operations::Job>, Error> {
        self.workers.get(&kind).filter(|tx| !tx.is_closed()).ok_or(Error::WorkerUnavailable(kind))
    }

    pub fn close(&mut self, policy: ClosePolicy) -> Result<Lifecycle, Rejection> {
        self.transition(|s| s.close(policy))
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The embedding authenticates the principal. No caller identity is accepted
    /// from the command envelope. Context zero belongs to the desktop.
    pub fn connect(&mut self, client: ClientId, grants: Grants) -> Connection {
        if let Some(old) = self.accounts.get(&client).and_then(|a| a.connection) {
            self.retire(old);
        } else if let Some(account) = self.accounts.get(&client) {
            self.disconnected.retain(|id| *id != client);
            self.writing.remove(&account.context);
        }
        self.generation += 1;
        let connection = Connection { session: self.id, client, generation: self.generation };
        // Never recycle the owner of history, file operations or old envelopes.
        let context = ContextId(self.generation);
        let account = self.accounts.entry(client).or_insert_with(|| Account {
            context,
            connection: None,
            grants: Grants::default(),
            replies: VecDeque::new(),
        });
        account.connection = Some(connection);
        account.grants = grants;
        connection
    }

    pub fn client(&mut self, connection: Connection) -> Result<Client<'_>, Error> {
        let account = self
            .accounts
            .get(&connection.client)
            .filter(|a| a.connection == Some(connection))
            .ok_or(Error::Disconnected)?;
        Ok(Client { context: account.context, connection, host: self })
    }

    pub fn disconnect(&mut self, connection: Connection) {
        if let Some(owner) = self.retire(connection) {
            if self.session.operations.has_file(owner) {
                self.writing.insert(owner, connection.client);
            } else {
                self.retain_disconnected(connection.client);
            }
        }
    }

    fn retain_disconnected(&mut self, client: ClientId) {
        self.disconnected.push_back(client);
        if self.disconnected.len() > MAX_DISCONNECTED {
            let oldest = self.disconnected.pop_front().unwrap();
            let account = self.accounts.remove(&oldest).unwrap();
            debug_assert!(account.connection.is_none());
            self.session.views.remove(&account.context);
        }
    }

    fn retire(&mut self, connection: Connection) -> Option<ContextId> {
        let account = self.accounts.get_mut(&connection.client).filter(|a| a.connection == Some(connection))?;
        account.connection = None;
        account.grants = Grants::default();
        let owner = account.context;
        self.observers.disconnect(owner);
        if self.lease.as_ref().is_some_and(|l| l.owner == owner) {
            self.lease = None;
        }
        self.transition(|s| s.disconnect(owner));
        Some(owner)
    }

    /// Supply monotonic time before processing input and when the next timer fires.
    pub fn advance_to(&mut self, now: Duration) {
        self.now = self.now.max(now);
        if let Some(lease) = self.lease.take_if(|l| self.now >= l.deadline) {
            // A delayed tick may cross several deadlines. Release the writer
            // before timing out clients that were still waiting at that point.
            self.observers.expire(lease.deadline);
            let _ = self.transition(|s| s.cancel(lease.owner, lease.id));
        }
        self.observers.expire(self.now);
    }

    pub fn next_deadline(&self) -> Option<Duration> {
        self.observers.deadline().into_iter().chain(self.lease.as_ref().map(|l| l.deadline)).min()
    }

    /// Process one trusted desktop command or worker update. Notifications are
    /// delivered only after the whole transition, including derived invalidations.
    pub fn transition<T>(&mut self, f: impl FnOnce(&mut Session) -> T) -> T {
        self.change(None, f)
    }

    fn change<T>(&mut self, command: Option<(ContextId, CommandId)>, f: impl FnOnce(&mut Session) -> T) -> T {
        let stamp = |s: &Session| {
            (
                s.lifecycle,
                s.revision,
                s.saved,
                s.draft,
                s.context_sequence,
                s.operations.sequence,
                s.view_sequence,
            )
        };
        let before = stamp(&self.session);
        let operations = self.session.operations.sequence;
        let result = f(&mut self.session);
        if !self.writing.is_empty() && operations != self.session.operations.sequence {
            let released: Vec<_> = self
                .writing
                .extract_if(.., |owner, _| !self.session.operations.has_file(*owner))
                .map(|(_, client)| client)
                .collect();
            for client in released {
                self.retain_disconnected(client);
            }
        }
        if self.session.lifecycle != Lifecycle::Ready {
            self.lease = None;
        }
        if before != stamp(&self.session) {
            self.sequence += 1;
            self.observers.publish(&self.session, self.sequence, command);
        }
        result
    }
}

/// Scoped script and remote API. Release this borrow before awaiting a result.
pub struct Client<'a> {
    host: &'a mut Host,
    connection: Connection,
    context: ContextId,
}

impl Client<'_> {
    fn account(&self) -> &Account {
        &self.host.accounts[&self.connection.client]
    }

    pub fn query(&self) -> View {
        let mut snapshot = self.host.session.snapshot(self.context);
        snapshot.draft = snapshot.draft.filter(|d| d.owner == self.context);
        View {
            context: self.context,
            view_state: self.host.session.view(self.context),
            session: self.host.id,
            sequence: self.host.sequence,
            snapshot,
            busy: snapshot.busy,
        }
    }

    /// Retained entries in chronological order, including the redo branch.
    pub fn history(&self) -> Vec<Entry> {
        self.host.session.history.iter().map(|change| change.entry).collect()
    }

    pub fn operation(&self, id: OperationId) -> Result<Operation, Error> {
        let op = self.host.session.operation(id).filter(|op| op.owner == self.context).ok_or(Error::Denied)?;
        if let Some(dest) = op.work.destination()
            && !self.account().grants.destinations.contains(&dest)
        {
            return Err(Error::Denied);
        }
        Ok(op)
    }
}

#[cfg(test)]
mod tests;
