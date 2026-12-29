//! Headless session for BW Lab's basic adjustments. Revisions cover the migrated
//! settings only. Each client selects a target independently of the shared values.
use crate::engine::{
    gradient::GradientMask,
    levels::{BasicAdjustments, Levels},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ContextId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[default]
    Photo,
    Gradient,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Brightness,
    Whites,
    Highlights,
    Midtones,
    Shadows,
    Blacks,
    Contrast,
    Soft,
    Hard,
    AmplifyWhites,
    AmplifyBlacks,
}

impl Field {
    fn slot(self, b: &mut BasicAdjustments) -> &mut i8 {
        match self {
            Self::Brightness => &mut b.brightness,
            Self::Whites => &mut b.whites,
            Self::Highlights => &mut b.highlights,
            Self::Midtones => &mut b.midtones,
            Self::Shadows => &mut b.shadows,
            Self::Blacks => &mut b.blacks,
            Self::Contrast => &mut b.contrast.amount,
            Self::Soft => &mut b.contrast.soft,
            Self::Hard => &mut b.contrast.hard,
            Self::AmplifyWhites => &mut b.contrast.amplify_whites,
            Self::AmplifyBlacks => &mut b.contrast.amplify_blacks,
        }
    }

    pub fn value(self, mut basic: BasicAdjustments) -> i8 {
        *self.slot(&mut basic)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Set(Field, i8),
    ResetBrightness,
    ResetContrast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    MissingGradient,
    OutOfRange,
    StaleRevision,
    TargetChanged,
}

/// Capture both assumptions so a delayed command cannot follow a tool switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    revision: u64,
    target: Target,
    edit: Edit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    pub revision: u64,
    pub target: Target,
    pub levels: Levels,
    pub mask: Option<GradientMask>,
}

impl Snapshot {
    pub fn basic(self) -> BasicAdjustments {
        match self.target {
            Target::Photo => self.levels.basic(),
            Target::Gradient => self.mask.expect("selected gradient exists").basic,
        }
    }

    pub fn command(self, edit: Edit) -> Command {
        Command { revision: self.revision, target: self.target, edit }
    }

    pub fn available(self, command: Command) -> Result<(), Rejection> {
        if self.revision != command.revision {
            return Err(Rejection::StaleRevision);
        }
        if self.target != command.target {
            return Err(Rejection::TargetChanged);
        }
        if let Edit::Set(_, value) = command.edit
            && !(-100..=100).contains(&value)
        {
            return Err(Rejection::OutOfRange);
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Session {
    revision: u64,
    levels: Levels,
    mask: Option<GradientMask>,
    targets: BTreeMap<ContextId, Target>,
}

impl Session {
    pub fn snapshot(&self, context: ContextId) -> Snapshot {
        Snapshot {
            revision: self.revision,
            target: self.targets.get(&context).copied().unwrap_or_default(),
            levels: self.levels,
            mask: self.mask,
        }
    }

    pub fn select(&mut self, context: ContextId, target: Target) -> Result<(), Rejection> {
        if target == Target::Gradient && self.mask.is_none() {
            return Err(Rejection::MissingGradient);
        }
        self.targets.insert(context, target);
        Ok(())
    }

    pub fn apply(&mut self, context: ContextId, command: Command) -> Result<Snapshot, Rejection> {
        let before = self.snapshot(context);
        before.available(command)?;
        let mut basic = before.basic();
        match command.edit {
            Edit::Set(field, value) => *field.slot(&mut basic) = value,
            Edit::ResetBrightness => basic = BasicAdjustments { contrast: basic.contrast, ..Default::default() },
            Edit::ResetContrast => basic.contrast = Default::default(),
        }
        if basic != before.basic() {
            match before.target {
                Target::Photo => self.levels = self.levels.with_basic(basic),
                Target::Gradient => self.mask.as_mut().ok_or(Rejection::MissingGradient)?.basic = basic,
            }
            self.revision += 1;
        }
        Ok(self.snapshot(context))
    }

    // Existing Levels and mask tools still supply complete values.
    pub(crate) fn replace_levels(&mut self, levels: Levels) {
        if self.levels != levels {
            self.levels = levels;
            self.revision += 1;
        }
    }

    pub fn replace_mask(&mut self, mask: Option<GradientMask>) {
        if self.mask != mask {
            self.mask = mask;
            if mask.is_none() {
                self.targets.clear();
            }
            self.revision += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: ContextId = ContextId(1);
    const B: ContextId = ContextId(2);

    #[test]
    fn targets_are_local_and_removal_reconciles_all_clients() {
        let mut session = Session::default();
        assert_eq!(session.select(A, Target::Gradient), Err(Rejection::MissingGradient));
        session.replace_mask(Some(GradientMask::default()));
        session.select(A, Target::Gradient).unwrap();
        let change = session.snapshot(A).command(Edit::Set(Field::Brightness, 35));
        let result = session.apply(A, change).unwrap();
        assert_eq!(result.basic().brightness, 35);
        assert_eq!(session.snapshot(B).basic().brightness, 0);
        assert_eq!(session.snapshot(B).mask, result.mask);
        session.select(B, Target::Gradient).unwrap();
        session.replace_mask(None);
        for client in [A, B] {
            assert_eq!(session.snapshot(client).target, Target::Photo);
        }
    }

    #[test]
    fn availability_matches_execution_and_rejections_are_atomic() {
        let mut session = Session::default();
        session.replace_mask(Some(GradientMask::default()));
        let photo = session.snapshot(A);
        session.select(A, Target::Gradient).unwrap();
        let selected = session.snapshot(A);
        for (command, reason) in [
            (photo.command(Edit::ResetContrast), Rejection::TargetChanged),
            (selected.command(Edit::Set(Field::Soft, -101)), Rejection::OutOfRange),
        ] {
            assert_eq!(selected.available(command), Err(reason));
            assert_eq!(session.apply(A, command), Err(reason));
            assert_eq!(session.snapshot(A), selected);
        }
        session.apply(B, photo.command(Edit::Set(Field::Blacks, 100))).unwrap();
        let stale = selected.command(Edit::ResetBrightness);
        let current = session.snapshot(A);
        assert_eq!(current.available(stale), Err(Rejection::StaleRevision));
        assert_eq!(session.apply(A, stale), Err(Rejection::StaleRevision));
        assert_eq!(session.snapshot(A), current);
    }

    #[test]
    fn resets_are_independent_and_no_ops_preserve_revision() {
        let mut session = Session::default();
        let mut apply = |edit| session.apply(A, session.snapshot(A).command(edit)).unwrap();
        apply(Edit::Set(Field::Hard, -100));
        apply(Edit::Set(Field::Whites, 40));
        let reset = apply(Edit::ResetBrightness);
        assert_eq!(reset.basic().whites, 0);
        assert_eq!(reset.basic().contrast.hard, -100);
        assert_eq!(apply(Edit::ResetBrightness), reset);
        let clean = apply(Edit::ResetContrast);
        assert_eq!(clean.basic(), BasicAdjustments::default());
        assert_eq!(clean.revision, 4);
    }
}
