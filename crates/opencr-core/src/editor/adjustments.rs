//! Operations on the global curve and the document's single gradient mask.
//! Apply deltas to the staged document so unrelated adjustments survive.
use super::{Document, Field, Rejection};
use crate::engine::{
    gradient::{GradientMask, Shape},
    levels::Handle,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LevelEdit {
    /// Normalized handle position. The curve enforces ordering just as it does for a drag.
    Move(Handle, f32),
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MaskEdit {
    Create(Shape),
    Shape(Shape),
    Exposure(f32),
    Inverted(bool),
    Rotation(f32),
    Feather(f32),
    Remove,
}

pub(super) fn validate_percent(value: i8) -> Result<(), Rejection> {
    if !(-100..=100).contains(&value) {
        return Err(Rejection::OutOfRange);
    }
    Ok(())
}

pub(super) fn validate_mask(mask: GradientMask) -> Result<(), Rejection> {
    MaskEdit::Shape(mask.shape).validate()?;
    MaskEdit::Exposure(mask.exposure).validate()?;
    for field in [
        Field::Brightness,
        Field::Whites,
        Field::Highlights,
        Field::Midtones,
        Field::Shadows,
        Field::Blacks,
        Field::Contrast,
        Field::Soft,
        Field::Hard,
        Field::AmplifyWhites,
        Field::AmplifyBlacks,
    ] {
        validate_percent(field.value(mask.basic))?;
    }
    Ok(())
}

impl LevelEdit {
    pub(super) fn validate(self) -> Result<(), Rejection> {
        if let Self::Move(_, value) = self
            && !(0.0..=1.0).contains(&value)
        {
            return Err(Rejection::OutOfRange);
        }
        Ok(())
    }

    pub(super) fn apply(self, doc: &mut Document) -> Result<(), Rejection> {
        self.validate()?;
        match self {
            Self::Move(handle, value) => doc.levels.move_to(handle, value),
            Self::Reset => doc.levels = doc.levels.reset_handles(),
        }
        Ok(())
    }
}

impl MaskEdit {
    pub(super) fn validate(self) -> Result<(), Rejection> {
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        let degrees = |v: f32| (-180.0..=180.0).contains(&v);
        // Radial handles may extend past the photo. The conversion to pixels
        // must remain finite even for the largest representable image extent.
        let radius = |r: f32| r > 0. && (r * u32::MAX as f32).is_finite();
        let valid = match self {
            Self::Create(shape) | Self::Shape(shape) => match shape {
                Shape::Linear { full, clear } => full != clear && full.into_iter().chain(clear).all(unit),
                Shape::Radial(e) => {
                    e.center.into_iter().all(unit)
                        && e.radii.into_iter().all(radius)
                        && degrees(e.angle)
                        && unit(e.feather)
                }
            },
            Self::Exposure(ev) => (-5.0..=5.0).contains(&ev),
            Self::Rotation(angle) => degrees(angle),
            Self::Feather(value) => unit(value),
            Self::Inverted(_) | Self::Remove => true,
        };
        if !valid {
            return Err(Rejection::OutOfRange);
        }
        Ok(())
    }

    pub(super) fn apply(self, doc: &mut Document) -> Result<(), Rejection> {
        self.validate()?;
        fn existing(doc: &mut Document) -> Result<&mut GradientMask, Rejection> {
            doc.mask.as_mut().ok_or(Rejection::MissingGradient)
        }
        fn radial(mask: &mut GradientMask) -> Result<&mut crate::engine::gradient::Ellipse, Rejection> {
            match &mut mask.shape {
                Shape::Radial(e) => Ok(e),
                Shape::Linear { .. } => Err(Rejection::NotRadial),
            }
        }
        match self {
            Self::Create(shape) => {
                if doc.mask.is_some() {
                    return Err(Rejection::GradientExists);
                }
                doc.mask = Some(GradientMask { shape, ..Default::default() });
            }
            Self::Shape(shape) => existing(doc)?.shape = shape,
            Self::Inverted(inverted) => existing(doc)?.inverted = inverted,
            Self::Exposure(ev) => existing(doc)?.exposure = ev,
            Self::Rotation(angle) => radial(existing(doc)?)?.angle = angle,
            Self::Feather(value) => radial(existing(doc)?)?.feather = value,
            Self::Remove => {
                doc.mask.take().ok_or(Rejection::MissingGradient)?;
            }
        }
        Ok(())
    }
}
