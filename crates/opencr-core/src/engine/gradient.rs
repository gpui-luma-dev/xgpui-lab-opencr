//! A linear selection on the shown photo. Store the handles as fractions, but
//! project in pixels so a diagonal stays perpendicular on a non-square photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearMask {
    pub full: [f32; 2],
    pub clear: [f32; 2],
    /// Stops at full coverage.
    pub exposure: f32,
}

impl Default for LinearMask {
    fn default() -> Self {
        Self { full: [0.5, 0.25], clear: [0.5, 0.75], exposure: 0. }
    }
}

impl LinearMask {
    /// xyz project (x, y, 1) onto the ramp. w is the extra gain at full coverage.
    pub(crate) fn projection(self, size: [u32; 2], transform: impl Fn([f32; 2]) -> [f32; 2]) -> [f32; 4] {
        let pixel = |[x, y]: [f32; 2]| transform([x * size[0] as f32, y * size[1] as f32]);
        let [x, y] = pixel(self.clear);
        let [u, v] = pixel(self.full);
        let (dx, dy) = (u - x, v - y);
        let length_squared = dx * dx + dy * dy;
        if length_squared < f32::EPSILON {
            return [0.; 4];
        }
        let (a, b) = (dx / length_squared, dy / length_squared);
        [a, b, -a * x - b * y, self.exposure.exp2() - 1.]
    }
}

#[cfg(test)]
#[test]
fn linear_mask_projects_in_photo_pixels() {
    let mut mask = LinearMask { full: [0., 0.], clear: [1., 1.], exposure: 1. };
    let project = |m: LinearMask| m.projection([200, 100], |p| p);
    let [a, b, c, gain] = project(mask);
    assert_eq!(gain, 1.);
    assert!((a * 100. + b * 50. + c - 0.5).abs() < 1e-6);
    assert!((a * 75. + b * 100. + c - 0.5).abs() < 1e-6);
    mask.clear = mask.full;
    assert_eq!(project(mask), [0.; 4]);
}

/// Prepared once per JPEG preview or histogram, in oriented photo pixels.
#[derive(Default, Clone, Copy)]
pub(crate) struct Ramp([f32; 4]);

impl Ramp {
    pub fn new(mask: Option<LinearMask>, size: [u32; 2]) -> Self {
        Self(mask.map_or([0.; 4], |m| m.projection(size, |p| p)))
    }

    pub fn weight(self, x: f32, y: f32) -> f32 {
        let [a, b, c, _] = self.0;
        (a * x + b * y + c).clamp(0., 1.)
    }

    pub fn expose(self, gray: usize, weight: f32) -> usize {
        let gain = 1. + weight * self.0[3];
        if gain == 1. {
            gray
        } else {
            super::histogram::bin_of(super::histogram::LINEAR[gray] * gain)
        }
    }
}
