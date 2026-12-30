use super::*;

fn churn(host: &mut Host, count: u64) {
    for n in 0..count {
        let c = host.connect(ClientId(1000 + n), Grants::default());
        let mut client = host.client(c).unwrap();
        let mut view = client.query().view_state;
        view.pan([2., 4.]);
        client.run(Action::SetView(view)).unwrap();
        host.disconnect(c);
    }
}

#[test]
fn disconnected_accounts_and_views_are_bounded_and_old_requests_expire() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let mut client = host.client(a).unwrap();
    let previous = client.context;
    let request = client
        .query()
        .command(CommandId(1), Action::SetView(ViewState { show_original: true, ..Default::default() }));
    client.execute(request.clone()).unwrap();
    host.disconnect(a);
    churn(&mut host, 100);
    assert!(host.accounts.len() <= MAX_DISCONNECTED);
    assert!(host.session.views.len() <= MAX_DISCONNECTED);
    assert!(!host.session.views.contains_key(&previous));
    let fresh = host.connect(A, full());
    let mut client = host.client(fresh).unwrap();
    assert_ne!(client.context, previous);
    assert_eq!(client.query().view_state, ViewState::default());
    assert_eq!(client.can_execute(&request), Err(Error::RetryExpired));
    assert_eq!(client.execute(request), Err(Error::RetryExpired));
    assert_eq!(client.run(set(10)).unwrap().id, CommandId(1));
}

#[test]
fn reconnect_refreshes_recency_and_replacing_a_connection_does_not_evict_anyone() {
    let mut host = Host::default();
    let live = host.connect(A, full());
    let oldest = host.connect(B, full());
    let mut owner = host.client(oldest).unwrap();
    let request = owner.query().command(CommandId(1), set(20));
    let receipt = owner.execute(request.clone()).unwrap();
    host.disconnect(oldest);
    churn(&mut host, MAX_DISCONNECTED as u64 - 1);
    let next = host.connect(A, full());
    host.disconnect(live);
    assert!(host.client(next).is_ok());
    let recent = host.connect(B, full());
    assert_eq!(host.client(recent).unwrap().execute(request.clone()), Ok(receipt));
    host.disconnect(recent);
    for id in [400, 401] {
        let c = host.connect(ClientId(id), Grants::default());
        host.disconnect(c);
    }
    assert!(!host.accounts.contains_key(&ClientId(1000)));
    let recent = host.connect(B, full());
    assert_eq!(host.client(recent).unwrap().execute(request), Ok(receipt));
    assert!(host.client(next).is_ok());
}

#[test]
fn pending_file_owners_survive_churn_and_enter_retention_after_completion() {
    let mut host = Host::default();
    let queue = host.register_worker(Worker::Export);
    let a = host.connect(A, full());
    let mut owner = host.client(a).unwrap();
    let command = owner.query().command(CommandId(1), Action::Export(FILE));
    let receipt = owner.execute(command.clone()).unwrap();
    let op = receipt.operation.unwrap();
    let job = queue.try_recv().unwrap();
    host.disconnect(a);
    churn(&mut host, 100);
    assert_eq!(host.accounts.len(), MAX_DISCONNECTED + 1);
    assert!(host.transition(|s| s.begin_write(job.attempt)));
    host.transition(|s| s.complete(job.attempt, Completion::Written));
    assert_eq!(host.accounts.len(), MAX_DISCONNECTED);
    let a = host.connect(A, full());
    assert_eq!(host.client(a).unwrap().execute(command.clone()), Ok(receipt));
    host.disconnect(a);
    churn(&mut host, 100);
    let a = host.connect(A, full());
    let mut fresh = host.client(a).unwrap();
    assert_eq!(fresh.execute(command), Err(Error::RetryExpired));
    assert_eq!(fresh.operation(op), Err(Error::Denied));
    assert!(queue.is_empty());
}
