//! Timings of the bender's hands: a drifted preset, and the reconfiguration it costs a frame.
//!
//! A video with `[drift]` asks for the preset at the frame's time ([`Hands::at`]) and
//! applies it through the simulator's kept reconfiguration
//! ([`Simulator::drift_to`]) before every frame. These benches time both on the
//! native still readout and the movie readout of the A520, a frame's time apart, so
//! they compare with the frame timings of `cargo bench -p vcb_core --bench stages`,
//! and a 30-frame movie clip with and without the hands, which adds what the moved
//! values cost the frames themselves (the SDRAM's cells, for one, follow its heat).
//!
//! Run with `cargo bench -p vcb_core --bench drift`.

use std::fs;
use std::path::Path;

use divan::Bencher;
use vcb_core::drift::Hands;
use vcb_core::preset::{Drift, Mode, Resolution};
use vcb_core::{Camera, Preset, Scene, Simulator};

fn main() {
    divan::main();
}

/// Presets benchmarked: a pot, a rail, and a hot sensor with a hot SDRAM.
const PRESETS: [&str; 3] = ["hpf", "dying-battery", "hot-board"];

/// Readouts benchmarked: the native still and the movie readout.
const MODES: [&str; 2] = ["still", "movie"];

/// Seconds between two frames: a 30 fps video.
const FRAME_S: f64 = 1.0 / 30.0;

/// Reads the A520 and a preset at native resolution in `mode`, with the default hands.
fn load(name: &str, mode: &str) -> (Camera, Preset) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &Path| fs::read_to_string(path).unwrap();
    let camera: Camera = toml::from_str(&read(&root.join("cameras/a520.toml"))).unwrap();
    let mut preset: Preset =
        toml::from_str(&read(&root.join(format!("presets/a520-{name}.toml")))).unwrap();
    preset.readout.mode = if mode == "movie" {
        Mode::Movie
    } else {
        Mode::Still
    };
    preset.readout.resolution = Resolution::Native;
    preset.drift = Some(Drift {
        jog_hz: 0.2,
        ..Drift::default()
    });
    (camera, preset)
}

/// The preset at the next frame's time: tracks and jogs.
#[divan::bench(args = PRESETS)]
fn hands_at(bencher: Bencher<'_, '_>, preset: &str) {
    let (camera, preset) = load(preset, "still");
    let mut hands = Hands::new(&camera, &preset);
    let mut time_s = 0.0;
    bencher.bench_local(|| {
        time_s += FRAME_S;
        hands.at(time_s)
    });
}

/// The knobs moved to the next frame's time on a running simulator, without the frame.
#[divan::bench(args = MODES, consts = [0, 1, 2], sample_count = 20)]
fn drift_to<const PRESET: usize>(bencher: Bencher<'_, '_>, mode: &str) {
    let (camera, preset) = load(PRESETS[PRESET], mode);
    let (width, height) = (camera.sensor.native_width, camera.sensor.native_height);
    let mut sim = Simulator::builder((camera, preset))
        .input_size(width, height)
        .build()
        .unwrap();
    let mut time_s = 0.0;
    bencher.bench_local(|| {
        time_s += FRAME_S;
        sim.drift_to(time_s).unwrap()
    });
}

/// Frames in the clip benchmark: a second of 30 fps video.
const CLIP_FRAMES: u64 = 30;

/// A 640 by 480 diagonal gradient, the size of a movie frame.
fn movie_scene() -> Scene {
    let (width, height) = (640, 480);
    let rgb: Vec<u8> = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                let v = ((x * 255 / width + y * 128 / height) % 256) as u8;
                [v, v / 2 + 60, 255 - v]
            })
        })
        .collect();
    Scene::from_srgb8(width, height, &rgb)
}

/// A second of movie at native resolution from power-on, with the hands (1) or without (0).
#[divan::bench(args = PRESETS, consts = [0, 1], sample_count = 5)]
fn clip<const HANDS: usize>(bencher: Bencher<'_, '_>, preset: &str) {
    let (camera, mut preset) = load(preset, "movie");
    if HANDS == 0 {
        preset.drift = None;
    }
    let scene = movie_scene();
    let mut sim = Simulator::builder((camera, preset))
        .input_size(scene.width(), scene.height())
        .build()
        .unwrap();
    bencher.bench_local(|| {
        sim.reset();
        for index in 0..CLIP_FRAMES {
            sim.drift_to(index as f64 * FRAME_S).unwrap();
            sim.frame(&scene, index);
        }
    });
}
