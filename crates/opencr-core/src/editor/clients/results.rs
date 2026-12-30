use super::*;
pub use operations::{Output, ResultData};
use operations::Status;

/// Capture this from the same observation as the document. The retained context
/// scopes the view and private draft, even when two revisions happen to agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResultVersion {
    pub session: SessionId,
    context: ContextId,
    pub output: Output,
    pub revision: u64,
    pub view_revision: u64,
    pub draft: Option<(TransactionId, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResultKey {
    pub version: ResultVersion,
    pub operation: OperationId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Availability {
    pub current: ResultVersion,
    pub requested: Option<(ResultKey, Status)>,
    pub available: Option<ResultKey>,
}

impl Availability {
    pub fn fresh(self) -> bool {
        self.available.is_some_and(|key| key.version == self.current)
    }
}

impl ResultVersion {
    pub(super) fn check(self, session: SessionId, context: ContextId) -> Result<(), Error> {
        if self.session != session {
            return Err(Error::WrongSession);
        }
        if self.context != context {
            return Err(Error::Denied);
        }
        Ok(())
    }

    pub(super) fn is_current(self, session: &Session, owner: ContextId) -> bool {
        self.revision == session.revision
            && self.view_revision == session.view(owner).revision
            && self.draft == session.draft.filter(|d| d.owner == owner).map(|d| (d.id, d.updates))
    }

    pub(super) fn key(self, op: &Operation) -> ResultKey {
        ResultKey {
            operation: op.id,
            version: Self {
                revision: op.input.revision,
                view_revision: op.input.view.expect("result view").revision,
                draft: op.input.draft,
                ..self
            },
        }
    }
}

impl View {
    pub fn version(&self, output: Output) -> ResultVersion {
        ResultVersion {
            session: self.session,
            context: self.context,
            output,
            revision: self.snapshot.revision,
            view_revision: self.view_state.revision,
            draft: self.snapshot.draft.map(|d| (d.id, d.updates)),
        }
    }
}

impl Client<'_> {
    /// Neither this query nor a wait starts a worker.
    pub fn availability(&self, output: Output) -> Availability {
        let session = &self.host.session;
        let current = self.query().version(output);
        let requested = session.latest_result_request(self.context, output).map(|op| (current.key(op), op.status));
        let available = session.available_result(self.context, output).map(|op| current.key(&op));
        Availability { current, requested, available }
    }

    pub(super) fn check_key(&self, key: ResultKey) -> Result<(), Error> {
        key.version.check(self.connection.session, self.context)?;
        let op = self.operation(key.operation)?;
        if !op.exact || op.work != key.version.output.work() || key.version.key(&op) != key {
            return Err(Error::Denied);
        }
        Ok(())
    }

    /// Retained data is immutable and may be older than the current version.
    pub fn read_result(&self, key: ResultKey) -> Result<ResultData, Error> {
        self.check_key(key)?;
        self.host.session.result_data(self.context, key.operation).ok_or(Error::ResyncRequired)
    }
}
