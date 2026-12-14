//! The processor demosaicing at the wrong mosaic phase, `[isp] cfa_phase`: `[1, 1]`
//! swaps red and blue, `[1, 0]` and `[0, 1]` develop greens as reds and blues in a maze
//! under a cast, the metering measures what the processor believes, and the sensor's
//! own mosaic stays as it was.

#![cfg(all(feature = "serde", feature = "test-util"))]

use vcb_core::isp::{AeMode, WbMode};
use vcb_core::preset::{IspOverride, Resolution};
use vcb_core::{Camera, Frame, Preset, Scene, Simulator};

const WIDTH: u32 = 96;
const HEIGHT: u32 = 72;

fn camera() -> Camera {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cameras/a520.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Linear sRGB to CIE XYZ (D65), dcraw's `xyz_rgb`, which the core's matrices use.
const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.412_453, 0.357_580, 0.180_423],
    [0.212_671, 0.715_160, 0.072_169],
    [0.019_334, 0.119_193, 0.950_227],
];

/// Returns the inverse of a 3 by 3 matrix.
fn inverse(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let cofactor = |r: usize, c: usize| {
        let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
        let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    let det: f64 = (0..3).map(|c| m[0][c] * cofactor(0, c)).sum();
    std::array::from_fn(|r| std::array::from_fn(|c| cofactor(c, r) / det))
}

/// The A520 with sensor primaries equal to linear sRGB and white balance gains of 1.
///
/// Swapping two of its channels swaps the same two of the developed frame's.
fn rgb_camera() -> Camera {
    let mut camera = camera();
    camera.isp.xyz_to_cam = inverse(SRGB_TO_XYZ);
    camera.isp.wb_r_gain = 1.0;
    camera.isp.wb_b_gain = 1.0;
    camera.lens.vignette_stops = 0.0;
    camera
}

/// A match-input still whose processor assumes its mosaic `phase` against the sensor's.
fn phased(phase: Option<[u8; 2]>, isp: &IspOverride) -> Preset {
    let mut preset = Preset::new("a520");
    preset.seed = 5;
    preset.readout.resolution = Resolution::MatchInput;
    preset.scene.headroom = 1.0;
    preset.isp = Some(IspOverride {
        cfa_phase: phase,
        ..isp.clone()
    });
    preset
}

fn simulator(camera: Camera, preset: Preset) -> Simulator {
    Simulator::builder((camera, preset))
        .input_size(WIDTH, HEIGHT)
        .build()
        .unwrap()
}

fn uniform(rgb: [u8; 3]) -> Scene {
    Scene::from_srgb8(WIDTH, HEIGHT, &rgb.repeat((WIDTH * HEIGHT) as usize))
}

/// The mean of each channel over the frame's interior, away from the demosaic's borders.
fn means(frame: &Frame) -> [f64; 3] {
    let mut sums = [0.0; 3];
    let mut count = 0.0;
    for y in 4..frame.height() - 4 {
        for x in 4..frame.width() - 4 {
            let pixel = frame.pixel(x, y);
            for c in 0..3 {
                sums[c] += f64::from(pixel[c]);
            }
            count += 1.0;
        }
    }
    sums.map(|s| s / count)
}

/// The mean absolute step between neighbouring pixels of the green channel: the maze.
fn maze(frame: &Frame) -> f64 {
    let mut sum = 0.0;
    let mut count = 0.0;
    for y in 4..frame.height() - 5 {
        for x in 4..frame.width() - 5 {
            let here = f64::from(frame.pixel(x, y)[1]);
            sum += (here - f64::from(frame.pixel(x + 1, y)[1])).abs();
            sum += (here - f64::from(frame.pixel(x, y + 1)[1])).abs();
            count += 2.0;
        }
    }
    sum / count
}

fn render(camera: &Camera, preset: Preset, scene: &Scene, frames: u64) -> Frame {
    let mut sim = simulator(camera.clone(), preset);
    for index in 0..frames - 1 {
        sim.frame(scene, index);
    }
    sim.frame(scene, frames - 1).clone()
}

#[test]
fn a_diagonal_phase_swaps_red_and_blue_of_a_flat_colour() {
    let camera = rgb_camera();
    let scene = uniform([200, 130, 60]);
    let plain = means(&render(
        &camera,
        phased(None, &IspOverride::default()),
        &scene,
        1,
    ));
    let swapped = means(&render(
        &camera,
        phased(Some([1, 1]), &IspOverride::default()),
        &scene,
        1,
    ));
    assert!(plain[0] > plain[2] + 60.0, "the field is orange: {plain:?}");
    for (got, want, name) in [
        (swapped[0], plain[2], "red"),
        (swapped[1], plain[1], "green"),
        (swapped[2], plain[0], "blue"),
    ] {
        assert!(
            (got - want).abs() < 2.5,
            "{name} is {got:.1} where the swap gives {want:.1}: {swapped:?} from {plain:?}"
        );
    }
}

#[test]
fn a_diagonal_phase_turns_a_red_field_blue_and_neutrals_warm_under_daylight() {
    let camera = camera();
    let red = means(&render(
        &camera,
        phased(Some([1, 1]), &IspOverride::default()),
        &uniform([190, 40, 30]),
        1,
    ));
    assert!(red[2] > red[0] + 40.0, "a red field developed {red:?}");
    let grey = means(&render(
        &camera,
        phased(Some([1, 1]), &IspOverride::default()),
        &uniform([118; 3]),
        1,
    ));
    assert!(
        grey[0] > grey[1] + 5.0 && grey[1] > grey[2] + 5.0,
        "grey developed {grey:?}"
    );
}

#[test]
fn an_odd_phase_on_one_axis_develops_a_maze_under_a_magenta_cast() {
    let camera = camera();
    let scene = uniform([118; 3]);
    let plain = render(&camera, phased(None, &IspOverride::default()), &scene, 1);
    let calm = maze(&plain);
    for phase in [[1, 0], [0, 1]] {
        let frame = render(
            &camera,
            phased(Some(phase), &IspOverride::default()),
            &scene,
            1,
        );
        let [r, g, b] = means(&frame);
        assert!(
            r > g + 30.0 && b > g + 30.0,
            "{phase:?}: grey developed [{r:.0}, {g:.0}, {b:.0}]"
        );
        let busy = maze(&frame);
        assert!(
            busy > 4.0 * calm && busy > 4.0,
            "{phase:?}: green steps of {busy:.2} levels against {calm:.2}"
        );
    }
}

#[test]
fn grey_world_takes_the_cast_back_and_leaves_the_maze() {
    let camera = camera();
    let scene = uniform([118; 3]);
    let auto = IspOverride {
        wb: Some(WbMode::Auto),
        ..IspOverride::default()
    };
    let plain = render(&camera, phased(None, &auto), &scene, 1);
    let frame = render(&camera, phased(Some([1, 0]), &auto), &scene, 1);
    let [r, g, b] = means(&frame);
    assert!(
        (r - g).abs() < 6.0 && (b - g).abs() < 6.0,
        "grey world left [{r:.1}, {g:.1}, {b:.1}]"
    );
    assert!(
        maze(&frame) > 4.0 * maze(&plain),
        "the maze went: {:.2} against {:.2}",
        maze(&frame),
        maze(&plain)
    );
}

#[test]
fn scene_metering_and_the_exposure_servo_agree_on_what_the_processor_believes() {
    let camera = camera();
    // A coloured scene, so a site taken for the wrong colour meters differently.
    let scene = uniform([200, 90, 40]);
    let servo = IspOverride {
        ae_mode: Some(AeMode::Servo),
        ae_tau_s: Some(0.01),
        ..IspOverride::default()
    };
    for phase in [None, Some([1, 0]), Some([1, 1])] {
        let mut sim = simulator(camera.clone(), phased(phase, &servo));
        sim.frame(&scene, 0);
        // The first frame is metered on the scene, the second by the servo on the raw.
        let metered = sim.exposure_scale();
        sim.frame(&scene, 1);
        let followed = sim.exposure_scale();
        assert!(
            (followed / metered - 1.0).abs() < 0.03,
            "{phase:?}: the scene metered {metered:.3}, the servo moved to {followed:.3}"
        );
    }
    let scale = |phase| {
        let mut sim = simulator(camera.clone(), phased(phase, &servo));
        sim.frame(&scene, 0);
        sim.exposure_scale()
    };
    let (own, shifted) = (scale(None), scale(Some([1, 0])));
    assert!(
        (shifted / own - 1.0).abs() > 0.05,
        "the meter read the same through the wrong mosaic: {own:.3} and {shifted:.3}"
    );
}

#[test]
fn the_phase_is_the_processors_alone() {
    let camera = camera();
    let scene = uniform([150, 110, 90]);
    let codes = |phase| {
        let mut sim = simulator(camera.clone(), phased(phase, &IspOverride::default()));
        sim.frame(&scene, 0);
        sim.codes().words().to_vec()
    };
    assert_eq!(
        codes(None),
        codes(Some([1, 1])),
        "the sensor's words changed"
    );
    assert_eq!(codes(Some([0, 0])), codes(None));
}
