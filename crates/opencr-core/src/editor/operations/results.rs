//! Exact client outputs are separate from the desktop's replaceable display samples.
use super::*;
use crate::engine::histogram::Histogram;
use std::sync::Arc;

/// One frame is at most 16 MiB. Keep a bounded set across all clients.
pub const MAX_PREVIEW_PIXELS: u64 = 4 * 1024 * 1024;
const MAX_RESULTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Preview,
    Histogram,
}

impl Output {
    pub(crate) fn work(self) -> Work {
        match self {
            Self::Preview => Work::Preview,
            Self::Histogram => Work::Histogram,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ResultData {
    /// Row-major sRGB pixels at the requested physical extent.
    Preview {
        size: [u32; 2],
        rgba: Arc<[u8]>,
    },
    Histogram(Arc<Histogram>),
}

impl ResultData {
    fn matches(&self, op: &Operation) -> bool {
        match (self, op.work) {
            (Self::Histogram(_), Work::Histogram) => true,
            (Self::Preview { size, rgba }, Work::Preview) => {
                let pixels = u64::from(size[0]) * u64::from(size[1]);
                op.input.view.is_some_and(|v| v.extent == *size)
                    && (1..=MAX_PREVIEW_PIXELS).contains(&pixels)
                    && rgba.len() == pixels as usize * 4
            }
            _ => false,
        }
    }
}

pub(super) struct Stored {
    id: OperationId,
    owner: ContextId,
    work: Work,
    draft: Option<TransactionId>,
    data: ResultData,
}

impl Operations {
    pub(super) fn remove_result(&mut self, id: OperationId) {
        self.results.retain(|result| result.id != id);
    }

    pub(super) fn remove_draft(&mut self, id: TransactionId) {
        self.results.retain(|result| result.draft != Some(id));
    }

    pub(super) fn remove_owner(&mut self, owner: ContextId) {
        self.results.retain(|result| result.owner != owner);
    }

    pub(crate) fn supersede_exact(&mut self, owner: ContextId) {
        self.resolve(Outcome::Superseded, |op| op.exact && op.owner == owner);
    }
}

impl Session {
    pub(crate) fn latest_result_request(&self, owner: ContextId, kind: Output) -> Option<&Operation> {
        let matches = |op: &&Operation| op.exact && op.owner == owner && op.work == kind.work();
        self.operations
            .active
            .values()
            .find(matches)
            .or_else(|| self.operations.finished.iter().rev().find(matches))
    }

    pub(crate) fn available_result(&self, owner: ContextId, kind: Output) -> Option<Operation> {
        let item = self.operations.results.iter().rev().find(|r| r.owner == owner && r.work == kind.work())?;
        self.operation(item.id)
    }

    pub(crate) fn result_data(&self, owner: ContextId, id: OperationId) -> Option<ResultData> {
        self.operations.results.iter().find(|r| r.owner == owner && r.id == id).map(|r| r.data.clone())
    }

    /// Install bytes and the terminal outcome in the same transition. A retired
    /// attempt cannot overwrite an accepted result, even after a worker retry.
    pub fn publish(&mut self, attempt: Attempt, data: ResultData) -> Option<Outcome> {
        let op = *self.operations.running(attempt)?;
        if !op.exact {
            return None;
        }
        let outcome = if data.matches(&op) {
            let results = &mut self.operations.results;
            results.retain(|r| r.owner != op.owner || r.work != op.work);
            if results.len() == MAX_RESULTS {
                results.pop_front();
            }
            results.push_back(Stored {
                id: op.id,
                owner: op.owner,
                work: op.work,
                draft: op.input.draft.map(|d| d.0),
                data,
            });
            Outcome::Succeeded { revision: op.input.revision }
        } else {
            Outcome::Failed(Failure::InvalidResult)
        };
        self.operations.finish(op.id, outcome);
        Some(outcome)
    }
}
