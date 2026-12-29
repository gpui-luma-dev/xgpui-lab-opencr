//! Monochrome levels in displayed (encoded) tones. The same curve drives the editor,
//! JPEG preview, RAW display pass, and redistribution of cached histogram counts.
use xgpui_curve::{
    func::{FunctionalCurve, LutOptions},
    geom::Point,
};
use super::histogram::{BINS, Histogram};

/// Signed percentages applied after the editable Levels curve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BasicAdjustments {
    pub brightness: i8,
    pub whites: i8,
    pub highlights: i8,
    pub midtones: i8,
    pub shadows: i8,
    pub blacks: i8,
    pub contrast: ContrastAdjustments,
}

/// Global and regional contrast in signed percentages, applied after brightness.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContrastAdjustments {
    pub amount: i8,
    pub soft: i8,
    pub hard: i8,
    pub amplify_whites: i8,
    pub amplify_blacks: i8,
}

fn percent(v: i8) -> f32 {
    f32::from(v.clamp(-100, 100)) / 100.
}

impl ContrastAdjustments {
    fn apply(self, mut tone: f32) -> f32 {
        // Each S-curve fixes black, middle gray and white. Increasing the
        // denominator's curvature concentrates the change around middle gray.
        // Compose individually monotone curves so stacked settings stay ordered.
        for (amount, gain, curvature) in [(self.amount, 0.28, 2.), (self.soft, 0.15, 0.), (self.hard, 0.44, 12.)] {
            if amount != 0 {
                let d = 2. * tone - 1.;
                tone += percent(amount) * gain * d * (1. - d * d) / (1. + curvature * d * d);
            }
        }

        // Stretch contrast around the center of each half. The squared envelope
        // returns both the offset and its slope to zero at the join.
        let (amount, t) = if tone < 0.5 {
            (self.amplify_blacks, 2. * tone)
        } else {
            (self.amplify_whites, 2. * tone - 1.)
        };
        let envelope = t * (1. - t);
        tone + 3. * percent(amount) * envelope * envelope * (2. * t - 1.)
    }
}

impl BasicAdjustments {
    fn apply(self, tone: f32) -> f32 {
        // Smoothly interpolate offsets at the quarter tones. Even opposite
        // extremes keep the slope positive: 2 * 0.08 * 1.5 / 0.25 < 1.
        let offsets = [self.blacks, self.shadows, self.midtones, self.highlights, self.whites];
        let x = tone.clamp(0., 1.) * 4.;
        let i = (x as usize).min(3);
        let t = x - i as f32;
        let smooth = |t: f32| t * t * (3. - 2. * t);
        let weight = smooth(t);
        let offset = percent(offsets[i]) * (1. - weight) + percent(offsets[i + 1]) * weight;

        // Add progressively more gain toward the clipping end of each slider.
        // Both ramps rise with input tone, so they cannot reverse tone order.
        let (distance, region, endpoint, sign) = if x >= 2. {
            (x - 2., self.highlights, self.whites, 1.)
        } else {
            (2. - x, self.shadows, self.blacks, -1.)
        };
        let outward = |value| (sign * percent(value)).max(0.).powi(3);
        let push = 0.18 * outward(region) * smooth(distance * 0.5)
            + 0.10 * outward(endpoint) * smooth((distance - 1.).max(0.));
        let y = (x * 0.25 + 0.08 * offset + sign * push).clamp(0., 1.);

        // Retain the gentle response near zero. The cubic term can drive
        // highlights past white or shadows below black at stronger settings.
        let b = percent(self.brightness);
        let gain = if b >= 0. { y } else { 1. - y };
        let light = y + 0.8 * b * y * (1. - y) + 0.5 * b.powi(3) * gain;
        self.contrast.apply(light.clamp(0., 1.))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    basic: BasicAdjustments,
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
        Self {
            basic: BasicAdjustments::default(),
            black: 0.,
            white: 1.,
            middle: 0.5,
            shadows: 0.25,
            highlights: 0.75,
        }
    }
}

impl Levels {
    pub fn basic(self) -> BasicAdjustments {
        self.basic
    }

    pub fn with_basic(self, basic: BasicAdjustments) -> Self {
        Self { basic, ..self }
    }

    pub fn reset_handles(self) -> Self {
        Self::default().with_basic(self.basic)
    }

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
        if self.basic == BasicAdjustments::default() {
            lut
        } else {
            lut.map(|tone| self.basic.apply(tone))
        }
    }

    pub fn table(self) -> [u8; BINS] {
        self.float_table().map(|value| (value * (BINS - 1) as f32).round() as u8)
    }

    pub(crate) fn remap(self, input: &Histogram) -> Histogram {
        // Treat each input bin as a unit interval centered on its tone. Walk the
        // monotone display LUT once to find where each output bin ends in input space.
        let lut = self.float_table().map(|tone| f64::from(tone) * (BINS - 1) as f64);
        let mut cumulative = [0_u64; BINS + 1];
        for (i, &count) in input.channels[3].iter().enumerate() {
            cumulative[i + 1] = cumulative[i] + u64::from(count);
        }

        let mut output = [0; BINS];
        let mut lo = 0;
        let mut previous = 0;
        for (i, count) in output[..BINS - 1].iter_mut().enumerate() {
            let edge = i as f64 + 0.5;
            // Lifted blacks and lowered whites can leave empty bins at either end.
            if edge <= lut[0] {
                continue;
            }
            if edge > lut[BINS - 1] {
                *count = (cumulative[BINS] - previous) as u32;
                previous = cumulative[BINS];
                break;
            }
            // Strict comparison keeps flat sections
            // on a half-tone boundary in the upper bin, matching round().
            while lut[lo + 1] < edge {
                lo += 1;
            }
            let x = lo as f64 + (edge - lut[lo]) / (lut[lo + 1] - lut[lo]);
            let bin = (x + 0.5) as usize;
            let fraction = (x + 0.5).fract();
            // Round cumulative counts so fractional contributions never lose pixels.
            let through = cumulative[bin] + (fraction * f64::from(input.channels[3][bin])).round() as u64;
            *count = (through - previous) as u32;
            previous = through;
        }
        output[BINS - 1] = (cumulative[BINS] - previous) as u32;
        Histogram { channels: [output; 4] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contrast_extremes_keep_the_curve_ordered_and_pivot_fixed() {
        for bits in 0..32 {
            let sign = |mask| if bits & mask == 0 { -100 } else { 100 };
            let contrast = ContrastAdjustments {
                amount: sign(1),
                soft: sign(2),
                hard: sign(4),
                amplify_whites: sign(8),
                amplify_blacks: sign(16),
            };
            assert_eq!([0., 0.5, 1.].map(|x| contrast.apply(x)), [0., 0.5, 1.]);
            let mut previous = 0.;
            for i in 1..=4096 {
                let y = contrast.apply(i as f32 / 4096.);
                assert!(y >= previous, "{contrast:?} at {i}");
                previous = y;
            }
        }
    }

    #[test]
    fn contrast_width_and_regional_separation_are_distinct() {
        let soft = ContrastAdjustments { soft: 100, ..Default::default() };
        let hard = ContrastAdjustments { hard: 100, ..Default::default() };
        let global = ContrastAdjustments { amount: 100, ..Default::default() };
        assert!(hard.apply(0.55) > global.apply(0.55) && global.apply(0.55) > soft.apply(0.55));
        assert!(soft.apply(0.9) > hard.apply(0.9));
        let whites = ContrastAdjustments { amplify_whites: 100, ..Default::default() };
        let blacks = ContrastAdjustments { amplify_blacks: 100, ..Default::default() };
        assert_eq!(whites.apply(0.125), 0.125);
        assert_eq!(blacks.apply(0.875), 0.875);
        assert!(whites.apply(0.625) < 0.625 && whites.apply(0.875) > 0.875);
        assert!(blacks.apply(0.125) < 0.125 && blacks.apply(0.375) > 0.375);
        let levels = Levels::default().with_basic(BasicAdjustments { contrast: global, ..Default::default() });
        assert!(levels.table()[64] < 64 && levels.table()[192] > 192);
    }

    #[test]
    fn light_sliders_can_clip_detail_before_the_endpoints() {
        let levels = |basic| Levels::default().with_basic(basic);
        let bright = levels(BasicAdjustments { brightness: 100, ..Default::default() });
        let dark = levels(BasicAdjustments { brightness: -100, ..Default::default() });
        assert_eq!(bright.float_table()[160], 1.);
        assert_eq!(dark.float_table()[95], 0.);
        assert!(bright.table()[128] < 255 && dark.table()[127] > 0);
        let half = levels(BasicAdjustments { brightness: 50, ..Default::default() });
        assert!(half.table()[220] < 255 && half.table()[240] == 255);
        let input = Histogram { channels: [[1; BINS]; 4] };
        assert!(bright.remap(&input).channels[3][255] >= 96);
        assert!(dark.remap(&input).channels[3][0] >= 96);

        let highlights = levels(BasicAdjustments { highlights: 100, ..Default::default() });
        let shadows = levels(BasicAdjustments { shadows: -100, ..Default::default() });
        assert_eq!(highlights.float_table()[210], 1.);
        assert_eq!(shadows.float_table()[45], 0.);
        assert_eq!(highlights.table()[96], 96);
        assert_eq!(shadows.table()[159], 159);
        let ends = levels(BasicAdjustments { whites: 100, blacks: -100, ..Default::default() });
        assert_eq!(ends.float_table()[230], 1.);
        assert_eq!(ends.float_table()[25], 0.);
        assert_eq!(ends.table()[128], 128);
    }

    #[test]
    fn basic_extremes_preserve_order_and_histogram_counts() {
        for bits in 0..64 {
            let sign = |mask| if bits & mask == 0 { -100 } else { 100 };
            let basic = BasicAdjustments {
                brightness: sign(1),
                highlights: sign(2),
                midtones: sign(4),
                shadows: sign(8),
                whites: sign(16),
                blacks: sign(32),
                ..Default::default()
            };
            let levels = Levels::default().with_basic(basic);
            let lut = levels.float_table();
            let mapped = levels.remap(&Histogram { channels: [[100; BINS]; 4] });
            let counts = mapped.channels[3];
            assert_eq!(counts.iter().sum::<u32>(), 100 * BINS as u32);
            let table = levels.table();
            assert!(counts[..table[0] as usize].iter().all(|&n| n == 0));
            assert!(counts[table[BINS - 1] as usize + 1..].iter().all(|&n| n == 0));
            assert!(lut.windows(2).all(|pair| pair[0] <= pair[1]));
        }
    }

    #[test]
    fn whites_and_blacks_adjust_only_the_outer_quarters() {
        let compress = BasicAdjustments { blacks: 100, whites: -100, ..Default::default() };
        let expand = BasicAdjustments { blacks: -100, whites: 100, ..Default::default() };
        let inner = [0.25, 0.5, 0.75];
        for basic in [compress, expand] {
            assert_eq!(inner.map(|x| basic.apply(x)), inner);
        }
        assert_eq!([0., 1.].map(|x| compress.apply(x)), [0.08, 0.92]);
        assert_eq!([0.01, 0.99].map(|x| expand.apply(x)), [0., 1.]);
    }

    #[test]
    fn basic_ranges_target_quarter_tones() {
        let tones = [0.25, 0.5, 0.75];
        for (index, basic) in [
            BasicAdjustments { shadows: 100, ..Default::default() },
            BasicAdjustments { midtones: 100, ..Default::default() },
            BasicAdjustments { highlights: 100, ..Default::default() },
        ]
        .into_iter()
        .enumerate()
        {
            let mut expected = tones;
            expected[index] += if index == 2 { 0.17 } else { 0.08 };
            for (tone, target) in tones.into_iter().zip(expected) {
                assert!((basic.apply(tone) - target).abs() < 1e-6);
            }
        }
        let darken = BasicAdjustments { brightness: -50, ..Default::default() };
        assert!(tones.iter().all(|&x| darken.apply(x) < x));
    }

    #[test]
    fn levels_remap_does_not_comb_a_smooth_ramp() {
        let input = Histogram { channels: [[1024; BINS]; 4] };
        let mut levels = Levels::default();
        levels.move_to(Handle::Shadows, 0.36);
        levels.move_to(Handle::Highlights, 0.66);
        let mapped = levels.remap(&input);
        let bins = &mapped.channels[3];
        let holes = bins.iter().filter(|&&n| n == 0).count();
        assert_eq!(holes, 0);
        // Reference a densely sampled ramp evaluated in the forward direction.
        let lut = levels.float_table();
        let mut reference = [0_u32; BINS];
        for sample in 0..BINS * 1024 {
            let x = ((sample as f64 + 0.5) / 1024. - 0.5).clamp(0., 255.);
            let lo = x as usize;
            let hi = (lo + 1).min(BINS - 1);
            let tone = f64::from(lut[lo]) * (1. - x.fract()) + f64::from(lut[hi]) * x.fract();
            reference[(tone * 255.).round() as usize] += 1;
        }
        assert!(bins.iter().zip(reference).all(|(&n, expected)| n.abs_diff(expected) <= 1));
        assert_eq!(mapped.total(), input.total());
    }

    #[test]
    fn levels_remap_preserves_clipping_and_real_gaps() {
        let mut bins = [0; BINS];
        bins[10] = 123;
        bins[128] = 456;
        bins[240] = 789;
        let input = Histogram { channels: [bins; 4] };
        let mut levels = Levels::default();
        assert_eq!(levels.remap(&input), input);
        levels.move_to(Handle::Black, 0.2);
        levels.move_to(Handle::White, 0.8);
        let mapped = levels.remap(&input);
        for channel in mapped.channels {
            assert_eq!(channel[0], 123);
            assert_eq!(channel[255], 789);
            assert_eq!(channel[126..132].iter().sum::<u32>(), 456);
        }
        assert_eq!(mapped.total(), input.total());
    }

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
