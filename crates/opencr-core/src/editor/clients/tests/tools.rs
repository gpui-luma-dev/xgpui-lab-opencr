use super::*;
use crate::{
    editor::{InputRoute, MaskEdit},
    engine::gradient::GradientMask,
};

const GRADIENT: Action = Action::Activate(Some(Tool::Gradient));

#[test]
fn activation_is_private_observable_and_does_not_acquire_the_writer() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, Grants::default());
    let mut reader = host.client(b).unwrap();
    assert_eq!(reader.run(GRADIENT), Err(Error::Denied));
    assert!(!reader.describe().iter().any(|d| d.name == "tool.activate"));
    let other = reader.observe(Filter::Document).unwrap();
    let mut client = host.client(a).unwrap();
    assert_eq!(client.run(GRADIENT), Err(Rejection::MissingGradient.into()));
    let start = client.observe(Filter::Document).unwrap();
    let activate = Action::Activate(Some(Tool::Levels));
    let receipt = client.run(activate.clone()).unwrap();
    assert_eq!(receipt.sequence, start.view.sequence + 1);
    assert_eq!(client.poll(start.subscription).unwrap().unwrap().command, Some(receipt.id));
    assert_eq!(client.run(activate).unwrap().sequence, receipt.sequence);
    assert_eq!(client.poll(start.subscription), Ok(None));
    assert_eq!(client.query().snapshot.revision, 0);
    assert!(client.history().is_empty());
    assert!(!client.query().busy);
    let mut reader = host.client(b).unwrap();
    assert_eq!(reader.poll(other.subscription), Ok(None));
    assert_eq!(reader.query().snapshot.input_route, InputRoute::Navigation);
    let b = host.connect(B, full());
    host.client(b).unwrap().run(set(7)).unwrap();
    host.disconnect(a);
    let a = host.connect(A, full());
    assert_eq!(host.client(a).unwrap().query().snapshot.active_tool, None);
}

#[test]
fn active_begin_checks_tool_and_target_and_suspension_preserves_ownership() {
    let mut host = Host::default();
    let a = host.connect(A, full());
    let b = host.connect(B, full());
    let mut client = host.client(a).unwrap();
    client.run(Action::Mask(MaskEdit::Create(GradientMask::default().shape))).unwrap();
    let start = Action::BeginActive { tool: Tool::Gradient, target: Target::Gradient };
    assert_eq!(client.run(start.clone()), Err(Rejection::ToolChanged.into()));
    client.run(GRADIENT).unwrap();
    let wrong = Action::BeginActive { tool: Tool::Gradient, target: Target::Photo };
    assert_eq!(client.run(wrong), Err(Rejection::TargetChanged.into()));
    assert_eq!(client.query().snapshot.target, Target::Photo);
    let id = client.run(start).unwrap().transaction.unwrap();
    client.run(Action::Suspend(id)).unwrap();
    assert_eq!(client.query().snapshot.input_route, InputRoute::TemporaryPan);
    assert_eq!(client.run(Action::Activate(None)), Err(Rejection::EditInProgress.into()));
    assert_eq!(client.run(Action::Commit(id)), Err(Rejection::Suspended.into()));
    let mut other = host.client(b).unwrap();
    other.run(Action::Activate(Some(Tool::Levels))).unwrap();
    assert_eq!(other.query().snapshot.input_route, InputRoute::Tool(Tool::Levels));
    assert_eq!(other.run(Action::Resume(id)), Err(Rejection::WrongInteraction.into()));
    let mut client = host.client(a).unwrap();
    client.run(Action::Resume(id)).unwrap();
    assert_eq!(client.query().snapshot.input_route, InputRoute::Tool(Tool::Gradient));
    client.run(Action::Cancel(id)).unwrap();
    let id = client.run(Action::BeginLevels).unwrap().transaction.unwrap();
    assert_eq!(client.query().snapshot.input_route, InputRoute::Tool(Tool::Levels));
    client.run(Action::Cancel(id)).unwrap();
    assert_eq!(client.query().snapshot.input_route, InputRoute::Tool(Tool::Gradient));
    client.run(Action::Select(Target::Gradient)).unwrap();
    client.run(Action::History(Direction::Undo)).unwrap();
    let state = client.query().snapshot;
    assert_eq!(state.target, Target::Photo);
    assert_eq!(state.input_route, InputRoute::Navigation);
    client.run(Action::History(Direction::Redo)).unwrap();
    assert_eq!(client.query().snapshot.active_tool, None);
    assert_eq!(host.client(b).unwrap().query().snapshot.active_tool, Some(Tool::Levels));
}
