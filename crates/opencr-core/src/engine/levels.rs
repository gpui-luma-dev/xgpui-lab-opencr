//! Monochrome levels in displayed (encoded) tones. The same curve drives the editor,
//! JPEG preview, RAW display pass, and redistribution of cached histogram counts.
use super::histogram::{BINS, Histogram};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    black: f32,
    white: f32,
    middle: f32,
    shadows: f32,
    highlights: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    Black,
    Shadows,
    Middle,
    Highlights,
    White,
}

impl Default for Levels {
    fn default() -> Self {
        Self { black: 0., white: 1., middle: 0.5, shadows: 0.25, highlights: 0.75 }
    }
}

impl Levels {
    pub fn point(self, handle: Handle) -> [f32; 2] {
        let mid = self.black + (self.white - self.black) * self.middle;
        match handle {
            Handle::Black => [self.black, 0.],
            Handle::Shadows => [(self.black + mid) * 0.5, self.shadows],
            Handle::Middle => [mid, 0.5],
            Handle::Highlights => [(self.white + mid) * 0.5, self.highlights],
            Handle::White => [self.white, 1.],
        }
    }

    pub fn move_to(&mut self, handle: Handle, value: f32) {
        match handle {
            Handle::Black => self.black = value.clamp(0., self.white - 0.1),
            Handle::White => self.white = value.clamp(self.black + 0.1, 1.),
            Handle::Middle => self.middle = ((value - self.black) / (self.white - self.black)).clamp(0.1, 0.9),
            Handle::Shadows => self.shadows = value.clamp(0., 0.5),
            Handle::Highlights => self.highlights = value.clamp(0.5, 1.),
        }
    }

    /// Monotone cubic interpolation. Harmonic-mean tangents keep flat segments flat.
    pub fn table(self) -> [u8; BINS] {
        use Handle::*;
        let points = [Black, Shadows, Middle, Highlights, White].map(|h| self.point(h));
        let slopes: [f32; 4] = std::array::from_fn(|i| {
            let [x, y] = points[i];
            (points[i + 1][1] - y) / (points[i + 1][0] - x)
        });
        let tangent = |i: usize| match i {
            0 => slopes[0],
            4 => slopes[3],
            _ => {
                let (a, b) = (slopes[i - 1], slopes[i]);
                2. * a * b / (a + b).max(f32::EPSILON)
            }
        };
        std::array::from_fn(|bin| {
            let x = bin as f32 / 255.;
            if x <= self.black {
                return 0;
            }
            if x >= self.white {
                return 255;
            }
            let i = points.partition_point(|p| p[0] <= x) - 1;
            let dx = points[i + 1][0] - points[i][0];
            let t = (x - points[i][0]) / dx;
            let u = 1. - t;
            let y = points[i][1] * u * u * (1. + 2. * t)
                + points[i + 1][1] * t * t * (1. + 2. * u)
                + dx * t * u * (u * tangent(i) - t * tangent(i + 1));
            (255. * y).round() as u8
        })
    }

    pub(crate) fn remap(self, input: &Histogram) -> Histogram {
        let mut output = [0; BINS];
        for (count, value) in input.channels[3].iter().zip(self.table()) {
            output[value as usize] += count;
        }
        Histogram { channels: [output; 4] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neutral_is_exact_and_extreme_edits_preserve_order_and_counts() {
        let mut levels = Levels::default();
        assert_eq!(levels.table(), std::array::from_fn(|i| i as u8));
        for (handle, value) in [
            (Handle::Black, 0.2),
            (Handle::White, 0.8),
            (Handle::Middle, 0.7),
            (Handle::Highlights, 1.),
            (Handle::Shadows, 0.),
            (Handle::Black, 1.),
        ] {
            levels.move_to(handle, value);
            let table = levels.table();
            assert!(table.windows(2).all(|pair| pair[0] <= pair[1]));
            assert_eq!(table[50], 0);
            assert_eq!(table[255], 255);
            assert_eq!(levels.remap(&Histogram { channels: [[1; BINS]; 4] }).total(), 256);
        }
    }
}
