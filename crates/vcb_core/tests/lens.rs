//! Lateral chromatic aberration of the lens, `[lens] lateral_ca_frac`, and a decentred
//! element, `[bend.optics] lateral_ca_frac` and `decentre_frac`: the red and blue images
//! scaled about the optical axis against green, by the same fraction at every size.

#![cfg(feature = "serde")]

use vcb_core::preset::{OpticsBend, Resolution};
use vcb_core::scene::{self, Channel};
use vcb_core::{Camera, Preset, Scene, Timing, math};

fn camera() -> Camera {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cameras/a520.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A match-input still whose lens is bent as `bend` says, the IR-cut filter in place.
fn bent(lateral_ca_frac: [f64; 2], decentre_frac: [f64; 2]) -> Preset {
    let mut preset = Preset::new("a520");
    preset.readout.resolution = Resolution::MatchInput;
    preset.bend.optics = Some(OpticsBend {
        ir_cut_pulled_frac: 0.0,
        lateral_ca_frac: Some(lateral_ca_frac),
        decentre_frac,
        ..OpticsBend::default()
    });
    preset
}

/// The scene stage's output for `input` through `preset`, at the input's size.
fn prepare(camera: &Camera, preset: &Preset, input: &Scene) -> Scene {
    let timing = Timing::derive(camera, preset, input.width(), input.height()).unwrap();
    let params = scene::Params::resolve(camera, preset, &timing).unwrap();
    let mut out = Scene::new(timing.sensor_width, timing.sensor_height);
    scene::prepare(&params, &mut scene::State::default(), input, &mut out);
    out
}

/// A black `width` by `height` input with soft grey dots, Gaussians of 1.5 px, at `dots`.
fn dots(width: u32, height: u32, dots: &[[f64; 2]]) -> Scene {
    let mut rgb = vec![0u8; (width * height * 3) as usize];
    for y in 0..height {
        for x in 0..width {
            let level: f64 = dots
                .iter()
                .map(|&[cx, cy]| {
                    let (dx, dy) = (f64::from(x) + 0.5 - cx, f64::from(y) + 0.5 - cy);
                    math::exp(-(dx * dx + dy * dy) / (2.0 * 1.5 * 1.5))
                })
                .sum();
            let byte = (180.0 * level.min(1.0)).round() as u8;
            let i = ((y * width + x) * 3) as usize;
            rgb[i..i + 3].fill(byte);
        }
    }
    Scene::from_srgb8(width, height, &rgb)
}

/// The centroid and the variance along each axis of `channel` within 8 px of `around`.
fn moments(scene: &Scene, channel: Channel, around: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let plane = scene.plane(channel);
    let (mut sum, mut first, mut second) = (0.0, [0.0; 2], [0.0; 2]);
    let lo = |c: f64| (c - 8.0).max(0.0) as u32;
    let hi = |c: f64, n: u32| ((c + 8.0) as u32).min(n - 1);
    for y in lo(around[1])..=hi(around[1], plane.height()) {
        for x in lo(around[0])..=hi(around[0], plane.width()) {
            let v = f64::from(plane.get(x, y));
            let p = [f64::from(x) + 0.5, f64::from(y) + 0.5];
            sum += v;
            for i in 0..2 {
                first[i] += v * p[i];
                second[i] += v * p[i] * p[i];
            }
        }
    }
    let centroid = first.map(|f| f / sum);
    let variance = [0, 1].map(|i| second[i] / sum - centroid[i] * centroid[i]);
    (centroid, variance)
}

/// The shift of `channel`'s image of the dot at `around` against green's, in pixels.
fn shift(scene: &Scene, channel: Channel, around: [f64; 2]) -> [f64; 2] {
    let (green, _) = moments(scene, Channel::Green, around);
    let (other, _) = moments(scene, channel, around);
    [other[0] - green[0], other[1] - green[1]]
}

#[test]
fn the_red_image_moves_out_by_its_fraction_at_the_corner_and_not_at_the_centre() {
    let camera = camera();
    let (width, height) = (400, 300);
    let (red, blue) = (0.008, -0.006);
    let centre = [200.0, 150.0];
    // Nine tenths of the way to the bottom-right corner.
    let corner = [380.0, 285.0];
    let input = dots(width, height, &[centre, corner]);
    let out = prepare(&camera, &bent([red, blue], [0.0, 0.0]), &input);
    for (channel, frac) in [(Channel::Red, red), (Channel::Blue, blue)] {
        let at_centre = shift(&out, channel, centre);
        assert!(
            at_centre[0].abs() < 0.01 && at_centre[1].abs() < 0.01,
            "{channel:?} moved {at_centre:?} px at the centre"
        );
        let at_corner = shift(&out, channel, corner);
        for axis in 0..2 {
            let expected = frac * (corner[axis] - centre[axis]);
            assert!(
                (at_corner[axis] - expected).abs() < 0.04,
                "{channel:?} moved {:.3} px along axis {axis} near the corner, expected {expected:.3}",
                at_corner[axis]
            );
        }
    }
    // Green stays where the lens without lateral colour puts it.
    let plain = {
        let mut preset = bent([0.0, 0.0], [0.0, 0.0]);
        preset.bend.optics = None;
        prepare(&camera, &preset, &input)
    };
    assert_eq!(out.plane(Channel::Green), plain.plane(Channel::Green));
}

#[test]
fn the_shift_is_the_same_fraction_of_the_half_diagonal_at_every_sensor_size() {
    let camera = camera();
    let frac = 0.01;
    let mut measured = Vec::new();
    for scale in [1.0, 2.0, 3.0] {
        let (width, height) = ((240.0 * scale) as u32, (180.0 * scale) as u32);
        let dot = [0.9 * f64::from(width), 0.1 * f64::from(height)];
        let input = dots(width, height, &[dot]);
        let out = prepare(&camera, &bent([frac, 0.0], [0.0, 0.0]), &input);
        let moved = shift(&out, Channel::Red, dot);
        let from_centre = [
            dot[0] - 0.5 * f64::from(width),
            dot[1] - 0.5 * f64::from(height),
        ];
        let distance = math::hypot(from_centre[0], from_centre[1]);
        let radial = (moved[0] * from_centre[0] + moved[1] * from_centre[1]) / distance;
        // The shift per distance from the axis: at the corner, the half diagonal's fraction.
        measured.push(radial / distance);
        assert!(
            (radial / distance - frac).abs() < 0.0005,
            "at {width} x {height} the red image moved {radial:.3} px out at {distance:.0} px"
        );
    }
    let spread = measured.iter().copied().fold(f64::MIN, f64::max)
        - measured.iter().copied().fold(f64::MAX, f64::min);
    assert!(spread < 0.0004, "shifts per distance {measured:?}");
}

#[test]
fn a_sub_pixel_shift_keeps_the_image_sharp() {
    let camera = camera();
    let frac = 0.005;
    // On the horizontal axis 100 px right of the centre: a shift of half a pixel.
    let dot = [300.0, 150.0];
    let input = dots(400, 300, &[dot]);
    let out = prepare(&camera, &bent([frac, 0.0], [0.0, 0.0]), &input);
    let moved = shift(&out, Channel::Red, dot);
    assert!((moved[0] - 0.5).abs() < 0.03, "moved {moved:?}");
    let (_, green) = moments(&out, Channel::Green, dot);
    let (_, red) = moments(&out, Channel::Red, dot);
    // Linear interpolation would add a quarter of a square pixel to the variance across.
    let magnified = green[0] * (1.0 + frac) * (1.0 + frac);
    assert!(
        (red[0] - magnified).abs() < 0.03 * green[0],
        "the red image's variance across is {:.3} px², green's {:.3} px²",
        red[0],
        green[0]
    );
}

#[test]
fn a_decentred_element_widens_the_fringes_towards_the_far_side() {
    let camera = camera();
    let (width, height) = (400, 300);
    let frac = 0.008;
    let (left, middle, right) = ([40.0, 150.0], [200.0, 150.0], [360.0, 150.0]);
    let input = dots(width, height, &[left, middle, right]);
    // The axis half the half width right of centre: at x = 300.
    let out = prepare(&camera, &bent([frac, 0.0], [0.5, 0.0]), &input);
    let axis = 300.0;
    let moves: Vec<f64> = [left, middle, right]
        .iter()
        .map(|&dot| {
            let moved = shift(&out, Channel::Red, dot)[0];
            let expected = frac * (dot[0] - axis);
            assert!(
                (moved - expected).abs() < 0.04,
                "the dot at x = {} moved {moved:.3} px, expected {expected:.3}",
                dot[0]
            );
            moved
        })
        .collect();
    assert!(moves[0].abs() > 3.0 * moves[2].abs(), "{moves:?}");
    // The centre's dot moves too: the decentred colour's uniform part.
    assert!(moves[1].abs() > 0.5, "{moves:?}");
}

#[test]
fn a_decentred_element_moves_the_vignetting_with_the_axis() {
    let camera = camera();
    let (width, height) = (400, 300);
    let input = Scene::from_srgb8(width, height, &vec![120; 400 * 300 * 3]);
    for (decentre, brightest) in [(0.0, 200.0), (0.5, 300.0), (-0.4, 120.0)] {
        let out = prepare(&camera, &bent([0.0, 0.0], [decentre, 0.0]), &input);
        let row = out.plane(Channel::Green).row(150);
        let peak = row
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(x, _)| x as f64 + 0.5)
            .unwrap();
        assert!(
            (peak - brightest).abs() <= 1.0,
            "decentred by {decentre}: the light peaks at x = {peak}, not {brightest}"
        );
    }
}

#[test]
fn the_near_infrared_takes_reds_magnification() {
    let camera = camera();
    let (width, height) = (400, 300);
    let frac = 0.01;
    let corner = [370.0, 280.0];
    let input = dots(width, height, &[corner]);
    let seated = prepare(&camera, &bent([frac, 0.0], [0.0, 0.0]), &input);
    let mut pulled_preset = bent([frac, 0.0], [0.0, 0.0]);
    if let Some(optics) = pulled_preset.bend.optics.as_mut() {
        optics.ir_cut_pulled_frac = 1.0;
    }
    let pulled = prepare(&camera, &pulled_preset, &input);
    // The visible green is the same in both; the difference is the near infrared alone.
    let mut nir = Scene::new(width, height);
    for (out, (with, without)) in nir
        .planes_mut()
        .into_iter()
        .zip(pulled.planes().into_iter().zip(seated.planes()))
    {
        for ((o, &a), &b) in out
            .data_mut()
            .iter_mut()
            .zip(with.data())
            .zip(without.data())
        {
            *o = a - b;
        }
    }
    let (visible, _) = moments(&seated, Channel::Green, corner);
    let (infrared, _) = moments(&nir, Channel::Green, corner);
    let centre = [200.0, 150.0];
    for axis in 0..2 {
        let expected = frac * (visible[axis] - centre[axis]);
        let moved = infrared[axis] - visible[axis];
        assert!(
            (moved - expected).abs() < 0.15,
            "the NIR image moved {moved:.3} px along axis {axis}, red's would be {expected:.3}"
        );
    }
}
