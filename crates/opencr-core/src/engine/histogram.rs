//! The displayed image's histogram: plain data, plus the CPU statement of the binning the GPU does.

pub const BINS: usize = 256;
/// Red, green, blue, then luma.
pub const CHANNELS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    /// Pixel counts per sRGB-encoded displayed value.
    pub channels: [[u32; BINS]; CHANNELS],
}

const SAMPLE_LIMIT: usize = 256 * 1024;

/// A bit per displayed tone, from black (0) through white (10).
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zones(u16);

impl Zones {
    pub const COUNT: usize = 11;

    pub fn toggle(&mut self, zone: usize) {
        assert!(zone < Self::COUNT);
        self.0 ^= 1 << zone;
    }

    pub fn contains(self, zone: usize) -> bool {
        self.0 & (1 << zone) != 0
    }

    /// The same equal-width zone mapping as the RAW display shader.
    pub(crate) fn contains_bin(self, bin: usize) -> bool {
        self.contains(bin * Self::COUNT / BINS)
    }

    pub(crate) fn bits(self) -> u16 {
        self.0
    }
}

/// Match GPUI's grayscale sprite shader, which weights the encoded JPEG channels.
pub(crate) fn jpeg_gray(r: usize, g: usize, b: usize) -> usize {
    jpeg_gray_f32(r as f32, g as f32, b as f32).round() as usize
}

pub(crate) fn jpeg_gray_f32(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(super) static LINEAR: std::sync::LazyLock<[f32; BINS]> = std::sync::LazyLock::new(|| {
    std::array::from_fn(|i| {
        let c = i as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    })
});

/// Weight in linear light, then encode for the same display axis as the GPU histogram.
pub(crate) fn luma_bin(r: usize, g: usize, b: usize) -> usize {
    bin_of(0.2126 * LINEAR[r] + 0.7152 * LINEAR[g] + 0.0722 * LINEAR[b])
}

impl Histogram {
    /// One sample per equal portion of the raster, or every pixel for small photos.
    /// Jitter within each portion so repeating textures do not alias with a fixed stride.
    pub(crate) fn sample_bgra(bytes: &[u8], grayscale: bool, width: usize, ramp: super::gradient::Ramp) -> Self {
        let pixels = bytes.len() / 4;
        let samples = pixels.min(SAMPLE_LIMIT);
        let mut channels = [[0; BINS]; CHANNELS];
        let mut seed = 1_u32;
        let mut start = 0;
        for i in 1..=samples {
            let end = (i as u64 * pixels as u64 / samples as u64) as usize;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let offset = ((u64::from(seed) * (end - start) as u64) >> 32) as usize;
            let index = (start + offset) * 4;
            start = end;
            let b = bytes[index] as usize;
            let g = bytes[index + 1] as usize;
            let r = bytes[index + 2] as usize;
            if grayscale {
                let pixel = index / 4;
                let weight = ramp.weight((pixel % width) as f32 + 0.5, (pixel / width) as f32 + 0.5);
                let gray = ramp.adjust_gray(jpeg_gray(r, g, b), weight);
                for bins in &mut channels {
                    bins[gray] += 1;
                }
                continue;
            }
            channels[0][r] += 1;
            channels[1][g] += 1;
            channels[2][b] += 1;
            channels[3][luma_bin(r, g, b)] += 1;
        }
        Self { channels }
    }

    pub fn from_flat(counts: &[u32]) -> Option<Self> {
        if counts.len() != BINS * CHANNELS {
            return None;
        }
        Some(Self { channels: std::array::from_fn(|c| std::array::from_fn(|b| counts[c * BINS + b])) })
    }

    /// The number of pixels counted: every pixel adds one count to each channel.
    #[cfg(test)]
    pub fn total(&self) -> u64 {
        self.channels[0].iter().map(|&n| u64::from(n)).sum()
    }

    /// The count a plot should scale to: the largest bin that is not an end bin. The end bins hold
    /// clipped pixels and would flatten everything else; a plot shows them cut off at the top.
    pub fn plot_peak(&self) -> u32 {
        self.peak_for(&[0, 1, 2, 3])
    }

    /// All channels in one overlay share a scale. Exclude clipped black and white.
    pub(crate) fn peak_for(&self, channels: &[usize]) -> u32 {
        channels.iter().flat_map(|&i| &self.channels[i][1..BINS - 1]).copied().max().unwrap_or(0)
    }
}

/// The bin of a displayed linear value: sRGB-encode it, so the axis follows perception, then round.
/// The CPU twin of `bin_of` in `histogram.wgsl`, for checking the GPU's counts.
pub fn bin_of(linear: f32) -> usize {
    let c = linear.clamp(0.0, 1.0);
    let encoded = if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_counts_rgb_and_linear_light_luma() {
        let counts =
            Histogram::sample_bgra(&[0, 0, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255], false, 3, Default::default());
        assert_eq!(counts.total(), 3);
        assert_eq!(counts.channels[0][255], 2);
        assert_eq!(counts.channels[1][255], 1);
        assert_eq!(counts.channels[2][255], 1);
        for bin in [0, 127, 255] {
            assert_eq!(counts.channels[3][bin], 1);
        }
    }

    #[test]
    fn large_jpegs_have_a_fixed_budget_spread_across_the_photo() {
        let mut bytes = vec![0; SAMPLE_LIMIT * 4 * 8];
        bytes[SAMPLE_LIMIT * 4 * 4..].fill(255);
        let counts = Histogram::sample_bgra(&bytes, false, 1, Default::default());
        for bins in counts.channels {
            assert_eq!(bins[0] as usize, SAMPLE_LIMIT / 2);
            assert_eq!(bins[255] as usize, SAMPLE_LIMIT / 2);
        }
    }

    #[test]
    fn binning_is_monotonic_covers_both_ends_and_clamps() {
        assert_eq!(bin_of(-1.0), 0);
        assert_eq!(bin_of(0.0), 0);
        assert_eq!(bin_of(1.0), BINS - 1);
        assert_eq!(bin_of(7.0), BINS - 1);
        let mut last = 0;
        for i in 0..=1000 {
            let bin = bin_of(i as f32 / 1000.0);
            assert!(bin >= last && bin < BINS);
            last = bin;
        }
        // Mid gray (18% linear) sits at the sRGB-encoded 0.46, near the middle of the axis.
        let gray = bin_of(0.18);
        assert!((115..=120).contains(&gray), "{gray}");
    }

    #[test]
    fn from_flat_round_trips_and_rejects_the_wrong_length() {
        let flat: Vec<u32> = (0..(BINS * CHANNELS) as u32).collect();
        let histogram = Histogram::from_flat(&flat).unwrap();
        assert_eq!(histogram.channels[2][5], 2 * BINS as u32 + 5);
        assert!(Histogram::from_flat(&flat[1..]).is_none());
    }

    #[test]
    fn plot_peak_ignores_the_clipped_end_bins() {
        let mut histogram = Histogram { channels: [[0; BINS]; CHANNELS] };
        for channel in &mut histogram.channels {
            channel[0] = 900;
            channel[BINS - 1] = 50;
            channel[100] = 30;
        }
        histogram.channels[1][100] = 40;
        assert_eq!(histogram.plot_peak(), 40);
        assert_eq!(histogram.total(), 980);
    }
}
