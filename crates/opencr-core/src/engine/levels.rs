//! Monochrome levels in displayed (encoded) tones. The same curve drives the editor,
//! JPEG preview, RAW display pass, and redistribution of cached histogram counts.
use xgpui_curve::{
    func::{FunctionalCurve, LutOptions},
    geom::Point,
};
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
        if !value.is_finite() {
            return;
        }
        match handle {
            Handle::Black => self.black = value.clamp(0., self.white - 0.1),
            Handle::White => self.white = value.clamp(self.black + 0.1, 1.),
            Handle::Middle => self.middle = ((value - self.black) / (self.white - self.black)).clamp(0.1, 0.9),
            Handle::Shadows => self.shadows = value.clamp(0., 0.5),
            Handle::Highlights => self.highlights = value.clamp(0.5, 1.),
        }
    }

    pub fn knots(self) -> [Point; 5] {
        use Handle::*;
        [Black, Shadows, Middle, Highlights, White].map(|handle| {
            let [x, y] = self.point(handle);
            Point::new(x.into(), y.into())
        })
    }

    pub fn curve(self) -> FunctionalCurve {
        FunctionalCurve::monotone(&self.knots()).expect("level constraints keep knots strictly ordered")
    }

    pub(crate) fn float_table(self) -> [f32; BINS] {
        // Sample the full display range so moved black and white points clip the tails.
        let mut lut = [0.; BINS];
        self.curve()
            .fill_lut_f32_with(&mut lut, LutOptions { domain: Some((0., 1.)), ..Default::default() })
            .expect("finite normalized levels domain");
        lut
    }

    pub fn table(self) -> [u8; BINS] {
        self.float_table().map(|value| (value * (BINS - 1) as f32).round() as u8)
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

    #[test]
    fn float_lut_holds_clipped_tails_and_retains_fractional_tones() {
        let mut levels = Levels::default();
        levels.move_to(Handle::Black, 0.2);
        levels.move_to(Handle::White, 0.8);
        levels.move_to(Handle::Middle, 0.65);
        levels.move_to(Handle::Middle, f32::NAN);
        let lut = levels.float_table();
        assert!(lut[..51].iter().all(|&v| v == 0.));
        assert!(lut[205..].iter().all(|&v| v == 1.));
        assert!(lut.windows(2).all(|p| p[0] <= p[1]));
        assert!((lut[128] * 255.).fract() > 0.001);
        for (v, byte) in lut.into_iter().zip(levels.table()) {
            assert!((v * 255. - f32::from(byte)).abs() <= 0.5);
        }
    }
}
