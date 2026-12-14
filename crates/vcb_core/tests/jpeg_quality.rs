//! The preset's JPEG quality, `[readout] jpeg`: one of the camera's own tables in place of
//! the readout mode's, reaching the direct round trip and the compressed buffer alike.

#![cfg(all(feature = "serde", feature = "test-util"))]

use std::str::FromStr;

use vcb_core::codec::{self, Quality};
use vcb_core::preset::{MemoryBend, Mode, Resolution};
use vcb_core::{Camera, Frame, Preset, Scene, Simulator, Timing, noise};

const WIDTH: u32 = 192;
const HEIGHT: u32 = 144;

fn camera() -> Camera {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cameras/a520.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Smooth gradients with soft texture: the ground where block edges show.
fn scene() -> Scene {
    let rgb: Vec<u8> = (0..HEIGHT)
        .flat_map(|y| {
            (0..WIDTH).flat_map(move |x| {
                let grain = noise::hash_u32(x, y, noise::salt("jpeg quality scene"), 1) % 7;
                [
                    (x * 170 / WIDTH + 40 + grain) as u8,
                    (y * 150 / HEIGHT + 60 + grain) as u8,
                    ((x + y) * 80 / (WIDTH + HEIGHT) + 90) as u8,
                ]
            })
        })
        .collect();
    Scene::from_srgb8(WIDTH, HEIGHT, &rgb)
}

/// A match-input readout in `mode` writing `jpeg`, its scan through a fault-free SDRAM or not.
fn preset(mode: Mode, jpeg: Option<Quality>, through_memory: bool) -> Preset {
    let mut preset = Preset::new("a520");
    preset.seed = 2;
    preset.readout.mode = mode;
    preset.readout.resolution = Resolution::MatchInput;
    preset.readout.jpeg = jpeg;
    preset.bend.memory = through_memory.then(|| MemoryBend {
        reaches_jpeg: true,
        ..MemoryBend::default()
    });
    preset
}

/// The first frame and, if it took the compressed buffer's path, its scan's length.
fn render(preset: Preset) -> (Frame, Option<usize>) {
    let mut sim = Simulator::builder((camera(), preset))
        .input_size(WIDTH, HEIGHT)
        .build()
        .unwrap();
    let frame = sim.frame(&scene(), 0).clone();
    (frame, sim.scan_len())
}

/// How much more the luma steps across 8-pixel block edges than within the blocks.
fn blockiness(frame: &Frame) -> f64 {
    let luma = |x: u32, y: u32| {
        let [r, g, b] = frame.pixel(x, y).map(f64::from);
        0.299 * r + 0.587 * g + 0.114 * b
    };
    let (mut edge, mut inner) = ((0.0, 0.0), (0.0, 0.0));
    for y in 0..frame.height() {
        for x in 1..frame.width() {
            let step = (luma(x, y) - luma(x - 1, y)).abs();
            let sums = if x % 8 == 0 { &mut edge } else { &mut inner };
            sums.0 += step;
            sums.1 += 1.0;
        }
    }
    (edge.0 / edge.1) / (inner.0 / inner.1)
}

#[test]
fn the_normal_tables_write_a_smaller_blockier_file_than_superfine() {
    let (superfine, superfine_len) = render(preset(Mode::Still, None, true));
    let (fine, fine_len) = render(preset(Mode::Still, Some(Quality::Fine), true));
    let (normal, normal_len) = render(preset(Mode::Still, Some(Quality::Normal), true));
    let lengths = [superfine_len, fine_len, normal_len].map(Option::unwrap);
    assert!(
        lengths[0] > lengths[1] && lengths[1] > lengths[2] && 2 * lengths[2] < lengths[0],
        "scans of {lengths:?} bytes from superfine to normal"
    );
    let blocks = [&superfine, &fine, &normal].map(blockiness);
    assert!(
        blocks[2] > blocks[0] + 0.15,
        "block edges step {blocks:?} times the inner steps from superfine to normal"
    );
    // The camera's own still quality, named, is the camera without the override.
    let (named, named_len) = render(preset(Mode::Still, Some(Quality::Superfine), true));
    assert_eq!(named, superfine);
    assert_eq!(named_len, superfine_len);
}

#[test]
fn the_override_reaches_the_compressed_buffer_as_the_direct_round_trip() {
    for jpeg in Quality::ALL {
        let (direct, none) = render(preset(Mode::Still, Some(jpeg), false));
        let (buffered, len) = render(preset(Mode::Still, Some(jpeg), true));
        assert!(none.is_none() && len.is_some());
        assert_eq!(
            buffered, direct,
            "{jpeg}: the scan's path differs from the direct one"
        );
    }
}

#[test]
fn a_movie_can_be_written_finer_than_its_mode() {
    // The A520's movie writes the normal tables; the photographer picks superfine.
    let (_, own) = render(preset(Mode::Movie, None, true));
    let (_, normal) = render(preset(Mode::Movie, Some(Quality::Normal), true));
    let (_, superfine) = render(preset(Mode::Movie, Some(Quality::Superfine), true));
    assert_eq!(own, normal);
    assert!(
        superfine.unwrap() > 2 * own.unwrap(),
        "{superfine:?} against {own:?}"
    );
}

#[test]
fn the_codec_takes_the_presets_tables() {
    let camera = camera();
    for mode in [Mode::Still, Mode::Movie] {
        for jpeg in Quality::ALL {
            let preset = preset(mode, Some(jpeg), false);
            let timing = Timing::derive(&camera, &preset, WIDTH, HEIGHT).unwrap();
            let params = codec::Params::resolve(&camera, &preset, &timing).unwrap();
            assert_eq!(params.quality, jpeg);
            assert_eq!(&params.tables, camera.jpeg.tables.get(jpeg));
        }
    }
}

#[test]
fn an_unknown_quality_names_the_cameras_tables() {
    let error = Quality::from_str("extra-fine").unwrap_err();
    assert!(error.is_config(), "{error}");
    let message = error.to_string();
    for name in ["superfine", "fine", "normal", "extra-fine"] {
        assert!(message.contains(name), "{message}");
    }
    for quality in Quality::ALL {
        assert_eq!(Quality::from_str(&quality.to_string()).unwrap(), quality);
    }
    let parsed = toml::from_str::<Preset>("camera = \"a520\"\n[readout]\njpeg = \"extra-fine\"\n");
    let message = parsed.unwrap_err().to_string();
    for name in ["superfine", "fine", "normal"] {
        assert!(message.contains(name), "{message}");
    }
}
