//! Run with cargo run -p opencr-core --example editor_clients. No window or network.
use opencr_core::editor::{
    Direction, Edit, Field, LevelEdit, MaskEdit, Target,
    clients::{Action, Client, ClientId, CommandId, Error, Grants, Host, WaitFor},
};
use opencr_core::engine::{
    gradient::{Ellipse, Shape},
    levels::Handle,
};
use std::time::Duration;

fn script(mut client: Client<'_>) -> Result<(), Error> {
    client.run(Action::Batch {
        target: Target::Photo,
        edits: vec![
            Edit::Set(Field::Brightness, 25),
            Edit::Set(Field::Contrast, 10),
            Edit::Levels(LevelEdit::Move(Handle::Middle, 0.6)),
            Edit::Mask(MaskEdit::Create(Shape::Radial(Ellipse::default()))),
            Edit::Mask(MaskEdit::Exposure(0.5)),
        ],
    })?;
    Ok(())
}

fn main() -> Result<(), Error> {
    let mut host = Host::default();
    let grants = Grants { edit: true, ..Default::default() };
    let author = host.connect(ClientId(1), grants.clone());
    let remote = host.connect(ClientId(2), grants.clone());
    let changed = host.client(remote)?.wait(WaitFor::Revision(1), Duration::from_secs(5))?;

    script(host.client(author)?)?;
    let applied = changed.try_recv().expect("the script completed synchronously")?;
    let mut client = host.client(remote)?;
    let view = client.query();
    assert_eq!(view.snapshot.revision, applied.revision);
    assert_eq!(view.snapshot.committed.levels.point(Handle::Middle)[0], 0.6);
    assert_eq!(view.snapshot.committed.mask.unwrap().exposure, 0.5);
    println!("Revision {} has brightness {}%", applied.revision, view.snapshot.basic().brightness);

    // Simulate a reply lost between committing Undo and delivering the receipt.
    let undo = view.command(CommandId(1), Action::History(Direction::Undo));
    client.execute(undo.clone())?;
    host.disconnect(remote);
    let reconnected = host.connect(ClientId(2), grants);
    let mut client = host.client(reconnected)?;
    let receipt = client.execute(undo)?;
    assert_eq!(client.query().snapshot.revision, 2);
    assert_eq!(client.query().snapshot.committed, Default::default());
    println!("Undo retry returned revision {} with Redo available", receipt.revision);
    Ok(())
}
