//! Local tone adjustments with a linear or radial selection.
//! Positions are fractions of the shown photo. Rotation and distances use pixels.
use super::levels::{BasicAdjustments, Levels};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientMask {
    pub shape: Shape,
    pub inverted: bool,
    /// Stops at full coverage.
    pub exposure: f32,
    pub basic: BasicAdjustments,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Linear { full: [f32; 2], clear: [f32; 2] },
    Radial(Ellipse),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipse {
    pub center: [f32; 2],
    /// Fractions of photo width and height before rotation.
    pub radii: [f32; 2],
    /// Clockwise degrees.
    pub angle: f32,
    /// Fraction of the radius used for the soft edge, from 0 to 1.
    pub feather: f32,
}

impl Default for Ellipse {
    fn default() -> Self {
        Self { center: [0.5; 2], radii: [0.25; 2], angle: 0., feather: 0.5 }
    }
}

impl Ellipse {
    /// Unit directions of the two handles in photo pixel space.
    pub fn axes(self) -> [[f32; 2]; 2] {
        let (s, c) = self.angle.to_radians().sin_cos();
        [[c, s], [-s, c]]
    }
}

impl Default for GradientMask {
    fn default() -> Self {
        Self {
            shape: Shape::Linear { full: [0.5, 0.25], clear: [0.5, 0.75] },
            inverted: false,
            exposure: 0.,
            basic: Default::default(),
        }
    }
}

/// Fixed GPU slots in compositing order. The selected slot lives in the
/// existing gradient_mask field so tools always edit a single value.
pub const MASK_SLOTS: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GradientLayers {
    pub(crate) selected: usize,
    pub(crate) parked: [Option<GradientMask>; MASK_SLOTS],
}

impl GradientLayers {
    pub fn selected(self) -> usize {
        self.selected
    }

    pub fn ordered(self, active: Option<GradientMask>) -> [Option<GradientMask>; MASK_SLOTS] {
        let mut masks = self.parked;
        masks[self.selected] = active;
        masks
    }

    pub(crate) fn has_edits(self) -> bool {
        self.parked.iter().flatten().any(|m| m.has_edits())
    }

    pub(crate) fn ramps(self, active: Option<GradientMask>, size: [u32; 2]) -> Ramps {
        let mut ramps = Ramps::default();
        for mask in self.ordered(active).into_iter().flatten().filter(|m| m.has_edits()) {
            ramps.items[ramps.len] = Ramp::new(Some(mask), size);
            ramps.len += 1;
        }
        ramps
    }
}

#[derive(Default)]
pub(crate) struct Ramps {
    items: [Ramp; MASK_SLOTS],
    len: usize,
}

impl Ramps {
    pub fn adjust(&self, mut gray: usize, x: f32, y: f32) -> usize {
        for ramp in &self.items[..self.len] {
            gray = ramp.adjust_gray(gray, ramp.weight(x, y));
        }
        gray
    }
}

impl GradientMask {
    pub(crate) fn has_edits(self) -> bool {
        self.exposure != 0. || self.basic != BasicAdjustments::default()
    }

    pub fn invert(&mut self) {
        self.inverted = !self.inverted;
    }
}

/// The two rows project (x, y, 1) into gradient coordinates. The first row's
/// last value is extra gain. The second encodes the radial edge (see WGSL).
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Ramp {
    u: [f32; 4],
    v: [f32; 4],
    // Encoded monochrome tones before the global Levels curve. All zero bypasses the table.
    tones: [f32; 256],
}

impl Default for Ramp {
    fn default() -> Self {
        bytemuck::Zeroable::zeroed()
    }
}

impl Ramp {
    pub fn new(mask: Option<GradientMask>, size: [u32; 2]) -> Self {
        Self::project(mask, size, |p| p)
    }

    pub fn project(mask: Option<GradientMask>, size: [u32; 2], transform: impl Fn([f32; 2]) -> [f32; 2]) -> Self {
        let Some(mask) = mask else { return Self::default() };
        let [w, h] = size.map(|s| s as f32);
        let pixel = |[x, y]: [f32; 2]| [x * w, y * h];
        let tones = if mask.basic == BasicAdjustments::default() {
            [0.; 256]
        } else {
            Levels::default().with_basic(mask.basic).float_table()
        };
        let gain = mask.exposure.exp2() - 1.;
        let row = |[x, y]: [f32; 2], [u, v]: [f32; 2], extra| {
            let (dx, dy) = (u - x, v - y);
            let length_squared = dx * dx + dy * dy;
            if length_squared < f32::EPSILON {
                return [0.; 4];
            }
            let (a, b) = (dx / length_squared, dy / length_squared);
            [a, b, -a * x - b * y, extra]
        };
        match mask.shape {
            Shape::Linear { full, clear } => {
                let (full, clear) = if mask.inverted { (clear, full) } else { (full, clear) };
                Self { u: row(transform(pixel(clear)), transform(pixel(full)), gain), v: [0.; 4], tones }
            }
            Shape::Radial(e) => {
                let [x, y] = pixel(e.center);
                let center = transform([x, y]);
                let [rx, ry] = pixel(e.radii);
                if rx <= 0. || ry <= 0. {
                    return Self::default();
                }
                let [a, b] = e.axes();
                let endpoint = |axis: [f32; 2], r| transform([x + axis[0] * r, y + axis[1] * r]);
                // Zero denotes linear. +/-1 denotes a hard edge.
                let edge = (1. + e.feather.clamp(0., 1.)) * if mask.inverted { -1. } else { 1. };
                Self { u: row(center, endpoint(a, rx), gain), v: row(center, endpoint(b, ry), edge), tones }
            }
        }
    }

    pub fn weight(&self, x: f32, y: f32) -> f32 {
        let dot = |[a, b, c, _]: [f32; 4]| a * x + b * y + c;
        let u = dot(self.u);
        let edge = self.v[3];
        if edge == 0. {
            return u.clamp(0., 1.);
        }
        let v = dot(self.v);
        let radius = (u * u + v * v).sqrt();
        let feather = edge.abs() - 1.;
        let t = ((1. - radius) / feather.max(1e-6)).clamp(0., 1.);
        let weight = t * t * (3. - 2. * t);
        if edge < 0. { 1. - weight } else { weight }
    }

    pub fn adjust_gray(&self, gray: usize, weight: f32) -> usize {
        let gain = 1. + weight * self.u[3];
        let gray = if gain == 1. {
            gray
        } else {
            super::histogram::bin_of(super::histogram::LINEAR[gray] * gain)
        };
        if self.tones[255] == 0. || weight == 0. {
            return gray;
        }
        let value = gray as f32;
        (value + weight * (self.tones[gray] * 255. - value)).round() as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_mask_projects_in_photo_pixels() {
        let ramp = |clear| {
            Ramp::new(
                Some(GradientMask {
                    shape: Shape::Linear { full: [0., 0.], clear },
                    inverted: false,
                    exposure: 1.,
                    ..Default::default()
                }),
                [200, 100],
            )
        };
        let m = ramp([1., 1.]);
        assert_eq!(m.u[3], 1.);
        assert!((m.weight(100., 50.) - 0.5).abs() < 1e-6);
        assert!((m.weight(75., 100.) - 0.5).abs() < 1e-6);
        assert_eq!(ramp([0., 0.]).u, [0.; 4]);
    }

    #[test]
    fn linear_inversion_complements_coverage_without_moving_handles() {
        let mut mask = GradientMask::default();
        let before = Ramp::new(Some(mask), [100, 100]);
        mask.invert();
        let after = Ramp::new(Some(mask), [100, 100]);
        for y in [0., 36., 50., 75., 99.] {
            assert!((before.weight(50., y) + after.weight(50., y) - 1.).abs() < 1e-6);
        }
    }

    #[test]
    fn radial_axes_feather_and_inversion_follow_photo_pixels() {
        let mut e = Ellipse { angle: 90., ..Default::default() };
        let ramp = |e, inverted| {
            Ramp::new(
                Some(GradientMask { shape: Shape::Radial(e), inverted, exposure: 1., ..Default::default() }),
                [200, 100],
            )
        };
        let m = ramp(e, false);
        assert_eq!(m.weight(100., 50.), 1.);
        assert_eq!(m.weight(130., 50.), 0.);
        assert!((m.weight(100., 87.5) - 0.5).abs() < 1e-5);
        assert!((ramp(e, true).weight(100., 80.) + m.weight(100., 80.) - 1.).abs() < 1e-5);
        e.feather = 0.;
        assert_eq!(ramp(e, true).weight(100., 99.), 0.);
        assert_eq!(ramp(e, true).weight(100., 101.), 1.);
    }
}
