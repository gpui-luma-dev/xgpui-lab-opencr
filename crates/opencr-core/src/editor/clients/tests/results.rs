use super::*;
use std::sync::Arc;
use crate::engine::histogram::Histogram;

fn counts() -> ResultData {
    ResultData::Histogram(Arc::new(Histogram { channels: [[1; 256]; 4] }))
}

fn request(client: &mut Client<'_>, output: Output) -> ResultKey {
    let version = client.query().version(output);
    client.run(Action::RequestResult(version)).unwrap().result.unwrap()
}

#[test]
fn discovery_replay_private_results_and_waiting_after_publication() {
    let mut host = Host::default();
    let a = host.connect(A, Grants::default());
    let b = host.connect(B, full());
    let mut reader = host.client(a).unwrap();
    let version = reader.query().version(Output::Histogram);
    let action = Action::RequestResult(version);
    assert!(!reader.describe().contains(&action.descriptor()));
    assert_eq!(reader.run(action.clone()), Err(Error::WorkerUnavailable(Worker::Histogram)));
    let jobs = host.register_worker(Worker::Histogram);
    let mut reader = host.client(a).unwrap();
    assert!(reader.describe().contains(&action.descriptor()));
    let initial = reader.observe(Filter::Result(Output::Histogram)).unwrap();
    assert_eq!(initial.availability.unwrap().available, None);
    assert!(jobs.is_empty());
    let command = initial.view.command(CommandId(2), action);
    reader.can_execute(&command).unwrap();
    let receipt = reader.execute(command.clone()).unwrap();
    let key = receipt.result.unwrap();
    assert_eq!(reader.execute(command), Ok(receipt));
    let job = jobs.try_recv().unwrap();
    assert!(jobs.is_empty());
    let waiting = reader.wait(WaitFor::Result(key), LEASE).unwrap();
    let mut other = host.client(b).unwrap();
    assert_eq!(other.run(Action::RequestResult(version)), Err(Error::Denied));
    assert!(matches!(other.wait(WaitFor::Result(key), LEASE), Err(Error::Denied)));
    assert!(matches!(other.read_result(key), Err(Error::Denied)));
    assert_eq!(host.transition(|s| s.publish(job.attempt, counts())), Some(Outcome::Succeeded { revision: 0 }));
    let ready = waiting.try_recv().unwrap().unwrap();
    assert_eq!(ready.result, Some(key));
    let mut reader = host.client(a).unwrap();
    let event = reader.poll(initial.subscription).unwrap().unwrap();
    assert_eq!(event.output, Some(Output::Histogram));
    assert_eq!(event.sequence, ready.sequence);
    assert_eq!(reader.wait(WaitFor::Result(key), Duration::ZERO).unwrap().try_recv(), Ok(Ok(ready)));
    let state = reader.availability(Output::Histogram);
    assert_eq!(state.available, Some(key));
    assert!(state.fresh());
    assert_eq!(reader.query().snapshot, initial.view.snapshot);
    assert!(matches!(reader.read_result(key), Ok(ResultData::Histogram(h)) if h.total() == 256));
    assert_eq!(host.client(b).unwrap().availability(Output::Histogram).available, None);
}

#[test]
fn stale_view_draft_and_history_cannot_satisfy_an_exact_wait() {
    let mut host = Host::default();
    let jobs = host.register_worker(Worker::Histogram);
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    let mut client = host.client(a).unwrap();
    let committed = request(&mut client, Output::Histogram);
    host.transition(|s| s.publish(jobs.try_recv().unwrap().attempt, counts()));
    let mut client = host.client(a).unwrap();
    let draft = client.run(begin()).unwrap().transaction.unwrap();
    let version = request(&mut client, Output::Histogram);
    let late = jobs.try_recv().unwrap();
    let waiter = client.wait(WaitFor::Result(version), LEASE).unwrap();
    client.run(Action::Update(draft, 15)).unwrap();
    assert_eq!(waiter.try_recv(), Ok(Err(Error::Superseded)));
    assert_eq!(client.run(Action::RequestResult(version.version)), Err(Error::Superseded));
    assert_eq!(host.transition(|s| s.publish(late.attempt, counts())), None);
    let mut client = host.client(a).unwrap();
    let state = client.availability(Output::Histogram);
    assert_eq!(state.available, Some(committed));
    assert!(!state.fresh());
    let update = request(&mut client, Output::Histogram);
    assert_eq!(update.version.draft, Some((draft, 1)));
    host.transition(|s| s.publish(jobs.try_recv().unwrap().attempt, counts()));
    let mut client = host.client(a).unwrap();
    client.run(Action::Cancel(draft)).unwrap();
    assert!(client.availability(Output::Histogram).available.is_none());
    assert!(client.read_result(update).is_err());
    let key = request(&mut client, Output::Histogram);
    let waiter = client.wait(WaitFor::Result(key), LEASE).unwrap();
    let mut view = client.query().view_state;
    view.pan([3., 1.]);
    client.run(Action::SetView(view)).unwrap();
    assert_eq!(waiter.try_recv(), Ok(Err(Error::Superseded)));
    assert_eq!(client.run(Action::RequestResult(key.version)), Err(Error::Superseded));
    let key = request(&mut client, Output::Histogram);
    let waiter = client.wait(WaitFor::Result(key), LEASE).unwrap();
    let mut writer = host.client(b).unwrap();
    writer.run(set(40)).unwrap();
    writer.run(Action::History(Direction::Undo)).unwrap();
    assert_eq!(waiter.try_recv(), Ok(Err(Error::Superseded)));
    assert!(
        std::iter::from_fn(|| jobs.try_recv().ok())
            .all(|job| host.transition(|s| s.publish(job.attempt, counts())).is_none())
    );
}

#[test]
fn timeout_retry_cancellation_and_bad_pixels_never_publish_the_wrong_frame() {
    let mut host = Host::default();
    let jobs = host.register_worker(Worker::Preview);
    let a = host.connect(A, full());
    let mut client = host.client(a).unwrap();
    for extent in [[0, 0], [u32::MAX, u32::MAX]] {
        let mut view = client.query().view_state;
        view.extent = extent;
        client.run(Action::SetView(view)).unwrap();
        let version = client.query().version(Output::Preview);
        assert_eq!(client.run(Action::RequestResult(version)), Err(Error::Rejected(Rejection::OutOfRange)));
    }
    assert!(jobs.is_empty());
    let mut view = client.query().view_state;
    view.extent = [1, 1];
    client.run(Action::SetView(view)).unwrap();
    let key = request(&mut client, Output::Preview);
    let waiter = client.wait(WaitFor::Result(key), LEASE).unwrap();
    let job = jobs.try_recv().unwrap();
    host.advance_to(LEASE);
    assert_eq!(waiter.try_recv(), Ok(Err(Error::Timeout)));
    let retry = host.transition(|s| {
        assert!(s.retry(job.attempt));
        s.dispatch(key.operation).unwrap()
    });
    let pixels = || ResultData::Preview { size: [1, 1], rgba: Arc::from([1, 2, 3, 255]) };
    assert_eq!(host.transition(|s| s.publish(job.attempt, pixels())), None);
    host.transition(|s| s.publish(retry.attempt, pixels()));
    let mut client = host.client(a).unwrap();
    let failed = request(&mut client, Output::Preview);
    let wait = client.wait(WaitFor::Result(failed), LEASE).unwrap();
    host.transition(|s| s.publish(jobs.try_recv().unwrap().attempt, counts()));
    assert_eq!(wait.try_recv().unwrap().unwrap().outcome, Some(Outcome::Failed(Failure::InvalidResult)));
    let mut client = host.client(a).unwrap();
    let cancelled = request(&mut client, Output::Preview);
    let wait = client.wait(WaitFor::Result(cancelled), LEASE).unwrap();
    client.run(Action::CancelOperation(cancelled.operation)).unwrap();
    assert_eq!(wait.try_recv().unwrap().unwrap().outcome, Some(Outcome::Cancelled));
    assert_eq!(client.availability(Output::Preview).available, Some(key));
    let last = request(&mut client, Output::Preview);
    let wait = client.wait(WaitFor::Result(last), LEASE).unwrap();
    host.disconnect(a);
    assert_eq!(wait.try_recv(), Ok(Err(Error::Disconnected)));
    let reconnected = host.connect(A, full());
    assert!(host.client(reconnected).unwrap().availability(Output::Preview).available.is_none());
}

#[test]
fn same_version_requests_are_distinct_and_eviction_cannot_return_a_different_result() {
    let mut host = Host::default();
    let queue = host.register_worker(Worker::Histogram);
    let owner = host.connect(A, full());
    let mut client = host.client(owner).unwrap();
    let first = request(&mut client, Output::Histogram);
    let wait = client.wait(WaitFor::Result(first), LEASE).unwrap();
    let second = request(&mut client, Output::Histogram);
    assert_eq!(first.version, second.version);
    assert_ne!(first.operation, second.operation);
    assert_eq!(wait.try_recv(), Ok(Err(Error::Superseded)));
    let late = queue.try_recv().unwrap();
    let accepted = queue.try_recv().unwrap();
    host.transition(|session| session.publish(accepted.attempt, counts()));
    assert_eq!(host.transition(|s| s.publish(late.attempt, counts())), None);
    let mut client = host.client(owner).unwrap();
    assert_eq!(client.availability(Output::Histogram).available, Some(second));
    let sub = client.observe(Filter::Result(Output::Histogram)).unwrap().subscription;
    for id in 100..108 {
        let other = host.connect(ClientId(id), Grants::default());
        request(&mut host.client(other).unwrap(), Output::Histogram);
        host.transition(|s| s.publish(queue.try_recv().unwrap().attempt, counts()));
    }
    let mut client = host.client(owner).unwrap();
    assert!(client.poll(sub).unwrap().is_some());
    assert_eq!(client.availability(Output::Histogram).available, None);
    assert!(matches!(client.read_result(second), Err(Error::ResyncRequired)));
    assert_eq!(client.wait(WaitFor::Result(second), LEASE).unwrap().try_recv(), Ok(Err(Error::ResyncRequired)));
}

#[test]
fn exact_jobs_reserve_desktop_capacity_and_close_resolves_waiters() {
    let mut host = Host::default();
    let queue = host.register_worker(Worker::Histogram);
    let first = host.connect(A, full());
    let mut client = host.client(first).unwrap();
    let key = request(&mut client, Output::Histogram);
    let wait = client.wait(WaitFor::Result(key), LEASE).unwrap();
    let job = queue.try_recv().unwrap();
    for i in 1..operations::MAX_BACKGROUND {
        let key = host.connect(ClientId(100 + i as u64), Grants::default());
        request(&mut host.client(key).unwrap(), Output::Histogram);
    }
    let other = host.connect(B, full());
    let mut client = host.client(other).unwrap();
    let version = client.query().version(Output::Histogram);
    assert_eq!(client.run(Action::RequestResult(version)), Err(Error::Operation(operations::Error::QueueFull)));
    host.transition(|s| {
        s.request(ContextId(0), Work::Preview).unwrap();
        s.request(ContextId(0), Work::Histogram).unwrap();
    });
    host.close(ClosePolicy::IfClean).unwrap();
    assert_eq!(wait.try_recv().unwrap().unwrap().outcome, Some(Outcome::Cancelled));
    assert_eq!(host.transition(|s| s.publish(job.attempt, counts())), None);
}
