//! The histogram counts what the display pass draws.
use super::*;

#[test]
#[ignore = "requires a GPU, no GUI or window"]
fn histogram_of_a_flat_patch_is_one_spike_that_follows_the_adjustments() {
    let mut develop = Develop::new().unwrap();
    develop.load(&frame(136, 136, |_, _, color| NEUTRAL[color as usize] * 0.3)).unwrap();
    let shot = Adjustments::as_shot(develop.as_shot_white());
    let base = histogram(&develop, shot);
    // Every pixel of the 128x128 image lands in one bin of every channel, and luma.
    for channel in 0..4 {
        assert_eq!(base.total(), 128 * 128);
        let bin = peak_bin(&base, channel);
        assert_eq!(base.channels[channel][bin], 128 * 128, "channel {channel} is a single spike");
        assert!(bin.abs_diff(bin_of(tone(0.3))) <= 1, "channel {channel}: bin {bin} for {}", bin_of(tone(0.3)));
    }
    // Brighter and darker move the spike the right way, to where the formula puts it.
    let up = histogram(&develop, Adjustments { exposure: 1.0, ..shot });
    let down = histogram(&develop, Adjustments { exposure: -1.0, ..shot });
    assert!(peak_bin(&up, 1).abs_diff(bin_of(tone(0.6))) <= 1, "{}", peak_bin(&up, 1));
    assert!(peak_bin(&down, 1).abs_diff(bin_of(tone(0.15))) <= 1, "{}", peak_bin(&down, 1));
    assert!(peak_bin(&down, 1) < peak_bin(&base, 1) && peak_bin(&base, 1) < peak_bin(&up, 1));
    // Pushed far enough, the highlights clip into the last bin.
    let blown = histogram(&develop, Adjustments { exposure: 5.0, ..shot });
    assert_eq!(blown.channels[1][BINS - 1], 128 * 128);
}

#[test]
#[ignore = "requires a GPU, no GUI or window"]
fn histogram_counts_the_pixels_the_display_pass_draws() {
    let mut develop = Develop::new().unwrap();
    develop.load(&frame(136, 136, |x, y, color| scene(x, y, color))).unwrap();
    let adjust = Adjustments {
        exposure: 0.4,
        contrast: 0.3,
        saturation: 0.2,
        vibrance: 0.5,
        grading: Grading { shadows: Tint { hue: 220.0, saturation: 0.6, luminance: 0.2 }, ..Default::default() },
        ..Adjustments::as_shot(develop.as_shot_white())
    };
    let counted = histogram(&develop, adjust);
    // The same 128x128 pixels, drawn 1:1, binned on the CPU.
    let view = View { viewport: [128, 128], center: [64.0, 64.0], zoom: 1.0, adjust, overlay: None };
    let drawn = draw(&develop, &view);
    let luma = xgpui_color::RgbDefinition::linear_space(xgpui_color::RgbSpace::DisplayP3).linear_to_xyz_d65_matrix()[1];
    let mut reference = Histogram { channels: [[0; BINS]; 4] };
    for pixel in drawn {
        for channel in 0..3 {
            reference.channels[channel][bin_of(pixel[channel])] += 1;
        }
        let y = (0..3).map(|i| luma[i] as f32 * pixel[i]).sum::<f32>();
        reference.channels[3][bin_of(y)] += 1;
    }
    assert_eq!(counted.total(), reference.total());
    for channel in 0..4 {
        // The drawn pixels went through half-float storage, so a few land one bin over: compare the
        // cumulative distributions, which such moves barely change.
        let (mut a, mut b, mut worst) = (0i64, 0i64, 0i64);
        for bin in 0..BINS {
            a += i64::from(counted.channels[channel][bin]);
            b += i64::from(reference.channels[channel][bin]);
            worst = worst.max((a - b).abs());
        }
        assert!(worst < 16384 / 50, "channel {channel}: cumulative counts differ by {worst} of 16384");
    }
}

#[test]
#[ignore = "requires a GPU, no GUI or window"]
fn zone_hatching_only_marks_matching_display_pixels_and_leaves_counts_unchanged() {
    use crate::engine::histogram::Zones;
    let mut develop = Develop::new().unwrap();
    develop.load(&frame(136, 136, |_, _, color| NEUTRAL[color as usize] * 0.3)).unwrap();
    let adjust = Adjustments::as_shot(develop.as_shot_white());
    let view = View { viewport: [128, 128], center: [64.0, 64.0], zoom: 1.0, adjust, overlay: None };
    let counts = histogram(&develop, adjust);
    let zone = peak_bin(&counts, 3) * Zones::COUNT / BINS;
    let original = draw(&develop, &view);
    let mut selection = Zones::default();
    selection.toggle((zone + 1) % Zones::COUNT);
    develop.set_zone_mask(selection);
    assert_eq!(draw(&develop, &view), original);
    selection.toggle(zone);
    develop.set_zone_mask(selection);
    let marked = draw(&develop, &view);
    assert!(marked[0][0] > original[0][0] && marked[0][1] < original[0][1]);
    assert_eq!(marked[4], original[4]);
    assert_eq!(counts, histogram(&develop, adjust));
    develop.set_zone_mask(Zones::default());
    assert_eq!(draw(&develop, &view), original);
}

#[test]
#[ignore = "requires a GPU, no GUI or window"]
fn client_capture_uses_its_own_curve_without_changing_desktop_or_original() {
    use crate::engine::{
        capture,
        levels::{Handle, Levels},
    };
    let mut develop = Develop::new().unwrap();
    develop.load(&frame(136, 136, |_, _, color| NEUTRAL[color as usize] * 0.3)).unwrap();
    let adjust = Adjustments { saturation: -1., ..Adjustments::as_shot(develop.as_shot_white()) };
    let view = View { viewport: [16, 16], center: [64., 64.], zoom: 1., adjust, overlay: None };
    let original = capture::render(&develop, &view).unwrap();
    let mut desktop = Levels::default();
    desktop.move_to(Handle::White, 0.7);
    develop.set_levels(desktop);
    let before = draw(&develop, &view);
    let mut requested = Levels::default();
    requested.move_to(Handle::Black, 0.5);
    let pixels = capture::start_with_levels(&develop, &view, requested).unwrap()().unwrap();
    assert!(pixels.rgba[0] < original.rgba[0]);
    assert_eq!(capture::render(&develop, &view).unwrap().rgba, original.rgba);
    assert_eq!(draw(&develop, &view), before);
}
