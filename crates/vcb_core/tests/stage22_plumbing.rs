//! The four small models of stage 22 in the preset and camera files: the JPEG quality,
//! the processor's mosaic phase, the lens's lateral colour and its decentring, and the
//! sensor's defects. They round-trip, name the offending field when out of range, render
//! the camera's own bytes when inert, and change a running simulator's state no more
//! than a knob does.

#![cfg(feature = "serde")]

use vcb_core::codec::Quality;
use vcb_core::preset::{IspOverride, Mode, OpticsBend, Resolution, SensorBend};
use vcb_core::{Camera, Frame, Preset, Reconfigured, Scene, Simulator};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 48;

/// Frames rendered from reset in each comparison.
const FRAMES: u64 = 3;

/// A name and what it sets on a preset.
type Section = (&'static str, fn(&mut Preset));

/// Copies one model from the second preset into the first.
type CopySection = (&'static str, fn(&mut Preset, &Preset));

/// The outcome of a reconfiguration that keeps every buffer and all state.
const KEPT: Reconfigured = Reconfigured::Kept {
    bus_reset: false,
    servo_reset: false,
};

fn camera_text() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cameras/a520.toml");
    std::fs::read_to_string(path).unwrap()
}

fn camera() -> Camera {
    toml::from_str(&camera_text()).unwrap()
}

/// The unbent camera in `mode`, with the sensor set to the scene's size.
fn clean(mode: Mode) -> Preset {
    let mut preset = Preset::new("a520");
    preset.seed = 4;
    preset.readout.mode = mode;
    preset.readout.resolution = Resolution::MatchInput;
    preset
}

/// The four models away from their defaults.
fn bent() -> Preset {
    let mut preset = Preset::new("a520");
    preset.readout.jpeg = Some(Quality::Normal);
    preset.isp = Some(IspOverride {
        cfa_phase: Some([1, 0]),
        ..IspOverride::default()
    });
    preset.bend.optics = Some(OpticsBend {
        ir_cut_pulled_frac: 0.0,
        lateral_ca_frac: Some([0.004, -0.003]),
        decentre_frac: [0.4, -0.2],
        ..OpticsBend::default()
    });
    preset.bend.sensor = Some(SensorBend {
        dead_columns_per_mpix: 1.5,
        hot_columns_per_mpix: 0.5,
        trap_columns_per_mpix: 2.0,
        trap_capacity_e: Some(800.0),
        dead_clusters_per_mpix: 3.0,
        hot_clusters_per_mpix: 1.0,
        ..SensorBend::default()
    });
    preset
}

fn scene() -> Scene {
    let rgb: Vec<u8> = (0..HEIGHT)
        .flat_map(|y| {
            (0..WIDTH).flat_map(move |x| {
                [
                    (x * 255 / WIDTH) as u8,
                    (y * 255 / HEIGHT) as u8,
                    ((x + y) * 2) as u8,
                ]
            })
        })
        .collect();
    Scene::from_srgb8(WIDTH, HEIGHT, &rgb)
}

fn frames(camera: &Camera, preset: &Preset) -> Vec<Frame> {
    let mut sim = Simulator::builder((camera.clone(), preset.clone()))
        .input_size(WIDTH, HEIGHT)
        .build()
        .unwrap();
    let scene = scene();
    (0..FRAMES).map(|i| sim.frame(&scene, i).clone()).collect()
}

#[test]
fn the_new_fields_round_trip_through_toml() {
    let preset = bent();
    preset.validate().unwrap();
    let text = toml::to_string(&preset).unwrap();
    for needle in [
        "jpeg = \"normal\"",
        "cfa_phase = [1, 0]",
        "lateral_ca_frac = [0.004, -0.003]",
        "decentre_frac = [0.4, -0.2]",
        "dead_columns_per_mpix = 1.5",
        "trap_capacity_e = 800",
        "hot_clusters_per_mpix = 1",
    ] {
        assert!(text.contains(needle), "missing {needle} in\n{text}");
    }
    let back: Preset = toml::from_str(&text).unwrap();
    assert_eq!(back, preset);

    // Inert fields are left out of the file.
    let mut heated = Preset::new("a520");
    heated.bend.sensor = Some(SensorBend {
        temperature_c: Some(60.0),
        ..SensorBend::default()
    });
    let text = toml::to_string(&heated).unwrap();
    assert!(
        !text.contains("per_mpix") && !text.contains("trap_capacity"),
        "{text}"
    );
    let plain = toml::to_string(&Preset::new("a520")).unwrap();
    assert!(
        !plain.contains("jpeg") && !plain.contains("cfa_phase"),
        "{plain}"
    );
}

#[test]
fn the_camera_file_carries_the_lenss_lateral_colour_and_old_files_parse_without_it() {
    let camera = camera();
    assert_eq!(camera.lens.lateral_ca_frac, [0.0, 0.0]);
    let text = camera_text();
    let line = text
        .lines()
        .find(|line| line.starts_with("lateral_ca_frac"))
        .expect("the camera file sets the lateral colour");
    assert!(line.contains("PROVISIONAL"), "{line}");
    let without = text
        .lines()
        .filter(|line| !line.starts_with("lateral_ca_frac"))
        .collect::<Vec<_>>()
        .join("\n");
    let old: Camera = toml::from_str(&without).unwrap();
    assert_eq!(old, camera);
}

#[test]
fn out_of_range_values_name_their_field() {
    let cases: [Section; 8] = [
        ("isp.cfa_phase", |p| {
            p.isp = Some(IspOverride {
                cfa_phase: Some([2, 0]),
                ..IspOverride::default()
            });
        }),
        ("bend.optics.lateral_ca_frac (blue)", |p| {
            p.bend.optics = Some(OpticsBend {
                lateral_ca_frac: Some([0.0, -0.06]),
                ..OpticsBend::default()
            });
        }),
        ("bend.optics.decentre_frac (x)", |p| {
            p.bend.optics = Some(OpticsBend {
                decentre_frac: [1.5, 0.0],
                ..OpticsBend::default()
            });
        }),
        ("bend.sensor.dead_columns_per_mpix", |p| {
            p.bend.sensor = Some(SensorBend {
                dead_columns_per_mpix: -1.0,
                ..SensorBend::default()
            });
        }),
        ("bend.sensor.hot_columns_per_mpix", |p| {
            p.bend.sensor = Some(SensorBend {
                hot_columns_per_mpix: 101.0,
                ..SensorBend::default()
            });
        }),
        ("bend.sensor.trap_columns_per_mpix", |p| {
            p.bend.sensor = Some(SensorBend {
                trap_columns_per_mpix: f64::NAN,
                ..SensorBend::default()
            });
        }),
        ("bend.sensor.trap_capacity_e", |p| {
            p.bend.sensor = Some(SensorBend {
                trap_capacity_e: Some(0.0),
                ..SensorBend::default()
            });
        }),
        ("bend.sensor.hot_clusters_per_mpix", |p| {
            p.bend.sensor = Some(SensorBend {
                hot_clusters_per_mpix: 1000.0,
                ..SensorBend::default()
            });
        }),
    ];
    for (field, set) in cases {
        let mut preset = Preset::new("a520");
        set(&mut preset);
        let error = preset.validate().unwrap_err();
        assert!(error.is_config());
        assert!(error.to_string().contains(field), "{field}: {error}");
        // The simulator refuses it too.
        let built = Simulator::builder((camera(), preset))
            .input_size(WIDTH, HEIGHT)
            .build();
        assert!(built.is_err(), "{field}");
    }
    let mut camera = camera();
    camera.lens.lateral_ca_frac = [0.08, 0.0];
    let error = camera.validate().unwrap_err();
    assert!(
        error.to_string().contains("lens.lateral_ca_frac (red)"),
        "{error}"
    );
}

#[test]
fn inert_settings_render_the_cameras_own_bytes() {
    let camera = camera();
    // The same models with a lateral colour of the camera's own, to be replaced by none.
    let mut fringed = camera.clone();
    fringed.lens.lateral_ca_frac = [0.01, -0.01];
    let inert: [Section; 5] = [
        ("the mode's own quality", |p| {
            p.readout.jpeg = Some(match p.readout.mode {
                Mode::Still => Quality::Superfine,
                Mode::Movie => Quality::Normal,
            });
        }),
        ("the camera's own phase", |p| {
            p.isp = Some(IspOverride {
                cfa_phase: Some([0, 0]),
                ..IspOverride::default()
            });
        }),
        ("a centred lens without lateral colour", |p| {
            p.bend.optics = Some(OpticsBend {
                ir_cut_pulled_frac: 0.0,
                lateral_ca_frac: Some([0.0, 0.0]),
                decentre_frac: [0.0, 0.0],
                ..OpticsBend::default()
            });
        }),
        ("a sensor without defects", |p| {
            p.bend.sensor = Some(SensorBend {
                trap_capacity_e: Some(2000.0),
                ..SensorBend::default()
            });
        }),
        ("all four together", |p| {
            p.readout.jpeg = Some(match p.readout.mode {
                Mode::Still => Quality::Superfine,
                Mode::Movie => Quality::Normal,
            });
            p.isp = Some(IspOverride {
                cfa_phase: Some([0, 0]),
                ..IspOverride::default()
            });
            p.bend.optics = Some(OpticsBend {
                ir_cut_pulled_frac: 0.0,
                lateral_ca_frac: Some([0.0, 0.0]),
                ..OpticsBend::default()
            });
            p.bend.sensor = Some(SensorBend::default());
        }),
    ];
    for mode in [Mode::Still, Mode::Movie] {
        let expected = frames(&camera, &clean(mode));
        for (name, set) in inert {
            let mut preset = clean(mode);
            set(&mut preset);
            assert!(
                frames(&camera, &preset) == expected,
                "{name} changed the {mode} frames"
            );
        }
        // A bend that takes the camera's lateral colour away renders the lens without it.
        let mut replaced = clean(mode);
        replaced.bend.optics = Some(OpticsBend {
            ir_cut_pulled_frac: 0.0,
            lateral_ca_frac: Some([0.0, 0.0]),
            ..OpticsBend::default()
        });
        assert!(frames(&fringed, &replaced) == expected, "{mode}");
        assert!(frames(&fringed, &clean(mode)) != expected, "{mode}");
    }
    // And every model, bent, changes the frame.
    let expected = frames(&camera, &clean(Mode::Still));
    let mut each = bent();
    each.seed = 4;
    each.readout.resolution = Resolution::MatchInput;
    let sections: [CopySection; 4] = [
        ("jpeg", |p, from| p.readout.jpeg = from.readout.jpeg),
        ("cfa_phase", |p, from| p.isp.clone_from(&from.isp)),
        ("lens", |p, from| p.bend.optics = from.bend.optics),
        ("defects", |p, from| p.bend.sensor = from.bend.sensor),
    ];
    for (name, copy) in sections {
        let mut preset = clean(Mode::Still);
        copy(&mut preset, &each);
        assert!(
            frames(&camera, &preset) != expected,
            "{name} left the frame alone"
        );
    }
}

#[test]
fn a_running_simulator_takes_the_new_models_as_knobs() {
    let camera = camera();
    let base = clean(Mode::Still);
    let mut target = bent();
    target.seed = base.seed;
    target.readout.resolution = Resolution::MatchInput;
    let scene = scene();
    let run = || {
        let mut sim = Simulator::builder((camera.clone(), base.clone()))
            .input_size(WIDTH, HEIGHT)
            .build()
            .unwrap();
        let before = sim.frame(&scene, 0).clone();
        assert_eq!(sim.set_preset(target.clone()).unwrap(), KEPT);
        let bent = sim.frame(&scene, 1).clone();
        assert_eq!(sim.set_preset(base.clone()).unwrap(), KEPT);
        (before, bent)
    };
    let (before, bent) = run();
    assert_ne!(before, bent);
    // The same sequence of knobs replays byte for byte.
    assert_eq!(run(), (before, bent));
}
