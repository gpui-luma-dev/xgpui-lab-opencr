//! One develop slider: its range, step, label and how it reads and writes the adjustments.
use crate::engine::adjust::{
    Adjustments, CONTRAST_RANGE, EXPOSURE_RANGE, SATURATION_RANGE, TEMPERATURE_RANGE, TINT_RANGE, UNIT_RANGE,
};
use crate::engine::geometry::STRAIGHTEN_RANGE;
use crate::engine::grading::Tint;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Whites,
    Blacks,
    Texture,
    Clarity,
    Dehaze,
    Vignette,
    Saturation,
    Vibrance,
    Temperature,
    Tint,
    NoiseLuminance,
    NoiseColor,
    /// Color grading: the tint of the range the picker selects, then how the ranges sit.
    GradeHue,
    GradeSaturation,
    GradeLuminance,
    Blending,
    Balance,
    Straighten,
}

impl Param {
    pub const ALL: [Param; COUNT] = [
        Self::Exposure,
        Self::Contrast,
        Self::Highlights,
        Self::Shadows,
        Self::Whites,
        Self::Blacks,
        Self::Texture,
        Self::Clarity,
        Self::Dehaze,
        Self::Vignette,
        Self::Saturation,
        Self::Vibrance,
        Self::Temperature,
        Self::Tint,
        Self::NoiseLuminance,
        Self::NoiseColor,
        Self::GradeHue,
        Self::GradeSaturation,
        Self::GradeLuminance,
        Self::Blending,
        Self::Balance,
        Self::Straighten,
    ];
    /// The selected range's sliders.
    pub const GRADE_TINT: [Param; 3] = [Self::GradeHue, Self::GradeSaturation, Self::GradeLuminance];
    /// The sliders of each group, in the order they appear.
    pub const WHITE_BALANCE: [Param; 2] = [Self::Temperature, Self::Tint];
    pub const TONE: [Param; 6] =
        [Self::Exposure, Self::Contrast, Self::Highlights, Self::Shadows, Self::Whites, Self::Blacks];
    pub const PRESENCE: [Param; 5] = [Self::Texture, Self::Clarity, Self::Dehaze, Self::Saturation, Self::Vibrance];

    pub const EFFECTS: [Param; 1] = [Self::Vignette];

    pub const NOISE: [Param; 2] = [Self::NoiseLuminance, Self::NoiseColor];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Exposure => "opencr-exposure",
            Self::Contrast => "opencr-contrast",
            Self::Highlights => "opencr-highlights",
            Self::Shadows => "opencr-shadows",
            Self::Whites => "opencr-whites",
            Self::Blacks => "opencr-blacks",
            Self::Texture => "opencr-texture",
            Self::Clarity => "opencr-clarity",
            Self::Dehaze => "opencr-dehaze",
            Self::Vignette => "opencr-vignette",
            Self::Saturation => "opencr-saturation",
            Self::Vibrance => "opencr-vibrance",
            Self::Temperature => "opencr-temperature",
            Self::Tint => "opencr-tint",
            Self::NoiseLuminance => "opencr-noise-luminance",
            Self::NoiseColor => "opencr-noise-color",
            Self::GradeHue => "opencr-grade-hue",
            Self::GradeSaturation => "opencr-grade-saturation",
            Self::GradeLuminance => "opencr-grade-luminance",
            Self::Blending => "opencr-grade-blending",
            Self::Balance => "opencr-grade-balance",
            Self::Straighten => "opencr-straighten",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Exposure => "Exposure",
            Self::Contrast => "Contrast",
            Self::Highlights => "Highlights",
            Self::Shadows => "Shadows",
            Self::Whites => "Whites",
            Self::Blacks => "Blacks",
            Self::Texture => "Texture",
            Self::Clarity => "Clarity",
            Self::Dehaze => "Dehaze",
            Self::Vignette => "Vignette",
            Self::Saturation => "Saturation",
            Self::Vibrance => "Vibrance",
            Self::Temperature => "Temperature",
            Self::Tint => "Tint",
            Self::NoiseLuminance => "Luminance",
            Self::NoiseColor => "Color",
            Self::GradeHue => "Hue",
            Self::GradeSaturation => "Saturation",
            Self::GradeLuminance => "Luminance",
            Self::Blending => "Blending",
            Self::Balance => "Balance",
            Self::Straighten => "Straighten",
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Exposure => EXPOSURE_RANGE,
            Self::Contrast => CONTRAST_RANGE,
            Self::Saturation => SATURATION_RANGE,
            Self::Temperature => TEMPERATURE_RANGE,
            Self::Tint => TINT_RANGE,
            Self::Blending | Self::GradeSaturation | Self::NoiseLuminance | Self::NoiseColor => (0.0, 1.0),
            Self::GradeHue => (0.0, 360.0),
            Self::Straighten => STRAIGHTEN_RANGE,
            _ => UNIT_RANGE,
        }
    }

    pub fn step(self) -> f32 {
        match self {
            Self::Temperature => 50.0,
            Self::Straighten => 0.1,
            Self::Tint | Self::GradeHue => 1.0,
            _ => 0.01,
        }
    }

    /// The grading sliders read and write the tint of `range`; the others ignore it.
    pub fn get(self, adjust: &Adjustments, range: usize) -> f32 {
        match self {
            Self::Exposure => adjust.exposure,
            Self::Contrast => adjust.contrast,
            Self::Highlights => adjust.highlights,
            Self::Shadows => adjust.shadows,
            Self::Whites => adjust.whites,
            Self::Blacks => adjust.blacks,
            Self::Texture => adjust.texture,
            Self::Clarity => adjust.clarity,
            Self::Dehaze => adjust.dehaze,
            Self::Vignette => adjust.vignette,
            Self::Saturation => adjust.saturation,
            Self::Vibrance => adjust.vibrance,
            Self::Temperature => adjust.temperature,
            Self::Tint => adjust.tint,
            Self::NoiseLuminance => adjust.noise_luminance,
            Self::NoiseColor => adjust.noise_color,
            Self::GradeHue => tint(adjust, range).hue,
            Self::GradeSaturation => tint(adjust, range).saturation,
            Self::GradeLuminance => tint(adjust, range).luminance,
            Self::Blending => adjust.grading.blending,
            Self::Balance => adjust.grading.balance,
            Self::Straighten => adjust.geometry.straighten,
        }
    }

    pub fn set(self, adjust: &mut Adjustments, range: usize, value: f32) {
        match self {
            Self::Exposure => adjust.exposure = value,
            Self::Contrast => adjust.contrast = value,
            Self::Highlights => adjust.highlights = value,
            Self::Shadows => adjust.shadows = value,
            Self::Whites => adjust.whites = value,
            Self::Blacks => adjust.blacks = value,
            Self::Texture => adjust.texture = value,
            Self::Clarity => adjust.clarity = value,
            Self::Dehaze => adjust.dehaze = value,
            Self::Vignette => adjust.vignette = value,
            Self::Saturation => adjust.saturation = value,
            Self::Vibrance => adjust.vibrance = value,
            Self::Temperature => adjust.temperature = value,
            Self::Tint => adjust.tint = value,
            Self::NoiseLuminance => adjust.noise_luminance = value,
            Self::NoiseColor => adjust.noise_color = value,
            Self::GradeHue => tint_mut(adjust, range).hue = value,
            Self::GradeSaturation => tint_mut(adjust, range).saturation = value,
            Self::GradeLuminance => tint_mut(adjust, range).luminance = value,
            Self::Blending => adjust.grading.blending = value,
            Self::Balance => adjust.grading.balance = value,
            Self::Straighten => adjust.geometry.straighten = value,
        }
    }

    pub fn display(self, value: f32) -> String {
        match self {
            Self::Exposure => format!("{value:+.2} EV"),
            Self::Temperature => format!("{value:.0} K"),
            Self::Tint => format!("{value:+.0}"),
            Self::Blending | Self::GradeSaturation | Self::NoiseLuminance | Self::NoiseColor => {
                format!("{:.0}", value * 100.0)
            }
            Self::GradeHue => format!("{value:.0}°"),
            Self::Straighten => format!("{value:+.1}°"),
            // The unit-range sliders show as -100 to +100.
            _ => format!("{:+.0}", value * 100.0),
        }
    }

    pub fn is_white_balance(self) -> bool {
        matches!(self, Self::Temperature | Self::Tint)
    }
}

/// The number of sliders.
pub const COUNT: usize = 22;

/// The tint of a grading range, in the picker's order: shadows, midtones, highlights, global.
pub fn tint(adjust: &Adjustments, range: usize) -> Tint {
    let g = &adjust.grading;
    [g.shadows, g.midtones, g.highlights, g.global][range]
}

pub fn tint_mut(adjust: &mut Adjustments, range: usize) -> &mut Tint {
    let g = &mut adjust.grading;
    [&mut g.shadows, &mut g.midtones, &mut g.highlights, &mut g.global]
        .into_iter()
        .nth(range)
        .expect("the range is one of four")
}
