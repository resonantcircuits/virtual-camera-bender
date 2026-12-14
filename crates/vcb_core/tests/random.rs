//! The roller (`vcb_core::random`): its range table, and the presets it rolls.
//!
//! The table covers every field of every bend section and the processor's (the app's
//! tests walk its knobs against it). A roll is deterministic, an ordinary
//! preset that validates, round-trips through TOML and renders; a family or section
//! roll leaves the rest of the preset and its seed byte for byte; rolls grow worse from
//! gentle to wrecked on average; no roll patches in more compounding sections than its
//! band's cap; names and descriptions are valid and vary. Rolled hands for a video
//! (`random::roll_drift`) validate, wander more the worse the band and jog rarely.

#![cfg(feature = "serde")]

use std::collections::{BTreeMap, BTreeSet};

use vcb_core::bus::{Function, Target};
use vcb_core::drift::Hands;
use vcb_core::preset::{
    AddressFault, AfeBend, BusBend, ClockBend, DataFault, FaultKind, IspOverride, LeakBend,
    MemoryBend, OpticsBend, RailBend, ReclockBend, ResetBend, Resolution, SensorBend,
    SensorOverride, SerialBend,
};
use vcb_core::random::{self, Band, Family, Kind, Number, Ranges, Scale, Scope, Section};
use vcb_core::{Camera, Preset, Scene, Simulator};

/// Width of the synthetic scene the rolls render.
const WIDTH: u32 = 48;

/// Height of the synthetic scene.
const HEIGHT: u32 = 36;

/// Bands with a bounded severity, from the gentlest.
const BANDS: [Band; 3] = [Band::Gentle, Band::Broken, Band::Wrecked];

/// Offset basis of 64-bit FNV-1a.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// Prime of 64-bit FNV-1a.
const FNV_PRIME: u64 = 0x0100_0000_01b3;

fn camera() -> Camera {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cameras/a520.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A gradient with a bright disc and a dark block, in 8-bit sRGB.
fn scene() -> Scene {
    let mut rgb = Vec::with_capacity((WIDTH * HEIGHT * 3) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (dx, dy) = (i64::from(x) - 34, i64::from(y) - 12);
            let pixel = if dx * dx + dy * dy <= 49 {
                [255, 252, 244]
            } else if (4..20).contains(&x) && (22..32).contains(&y) {
                [10, 9, 12]
            } else {
                [
                    (220 - 180 * x / WIDTH) as u8,
                    (50 + 150 * y / HEIGHT) as u8,
                    (60 + 150 * x / WIDTH) as u8,
                ]
            };
            rgb.extend(pixel);
        }
    }
    Scene::from_srgb8(WIDTH, HEIGHT, &rgb)
}

/// Renders frame 0 of the scene through `preset` at the scene's size.
fn render(camera: &Camera, preset: &Preset, scene: &Scene) -> Vec<u8> {
    let mut preset = preset.clone();
    preset.readout.resolution = Resolution::MatchInput;
    let mut sim = Simulator::builder((camera.clone(), preset))
        .input_size(WIDTH, HEIGHT)
        .build()
        .unwrap_or_else(|error| panic!("a rolled preset does not resolve: {error}"));
    sim.frame(scene, 0).rgb().to_vec()
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
    })
}

/// Every scope a new camera can be rolled with.
fn scopes() -> Vec<Scope> {
    std::iter::once(Scope::All)
        .chain(Family::ALL.into_iter().map(Scope::Family))
        .collect()
}

/// How many compounding circuit sections `preset` sets.
fn compounding(preset: &Preset) -> usize {
    Section::ALL
        .iter()
        .filter(|section| section.compounds() && section.is_set(preset))
        .count()
}

/// `preset` without the sections of `sections`.
fn without(preset: &Preset, sections: &[Section]) -> Preset {
    sections.iter().fold(preset.clone(), |preset, &section| {
        random::clear(&preset, section)
    })
}

/// A preset with every section set, each by a section roll, at `band`.
fn every_section(camera: &Camera, band: Band) -> Preset {
    Section::ALL
        .iter()
        .enumerate()
        .fold(Preset::new("a520"), |preset, (index, &section)| {
            random::roll_section(&preset, camera, section, band, 1000 + index as u64)
        })
}

#[test]
fn the_same_seed_scope_and_band_give_the_same_preset() {
    let camera = camera();
    for scope in scopes() {
        for band in Band::ALL {
            for seed in [0, 1, 17, 4_000_000_007] {
                let first = random::roll(&camera, seed, scope, band);
                let second = random::roll(&camera, seed, scope, band);
                assert_eq!(first, second, "{scope:?} {band} seed {seed}");
                assert_eq!(
                    toml::to_string(&first).unwrap(),
                    toml::to_string(&second).unwrap()
                );
            }
        }
    }
    let distinct: BTreeSet<String> = (0..40)
        .map(|seed| {
            toml::to_string(&random::roll(&camera, seed, Scope::All, Band::Broken)).unwrap()
        })
        .collect();
    assert_eq!(distinct.len(), 40, "forty seeds roll forty presets");
}

/// Pins the bytes of a few rolls, so a platform that rounds a value differently fails.
///
/// The roller draws from the crate's PCG streams, computes its curves through
/// `vcb_core::math` and rounds through exactly rounded formatting, so the files are the
/// same everywhere. After an intended change of the table or the tuning, print the new
/// hash with `cargo test -p vcb_core --test random -- --nocapture` and update it.
#[test]
fn rolls_have_the_same_bytes_on_every_platform() {
    let camera = camera();
    let mut text = String::new();
    for band in Band::ALL {
        for seed in 1..=6 {
            text.push_str(
                &toml::to_string(&random::roll(&camera, seed, Scope::All, band)).unwrap(),
            );
        }
    }
    let hash = fnv1a(text.as_bytes());
    println!("rolls hash: {hash:#018x}");
    assert_eq!(
        hash, PINNED_ROLLS,
        "the rolls changed; see this test's documentation"
    );
}

/// The FNV-1a hash of the TOML of seeds 1 to 6 in every band, whole-camera rolls.
const PINNED_ROLLS: u64 = 0xc9c7_13a5_14d7_a715;

#[test]
fn every_roll_validates_round_trips_and_renders() {
    let camera = camera();
    let scene = scene();
    let mut rolls = 0;
    for (index, scope) in scopes().into_iter().enumerate() {
        for band in Band::ALL {
            let seeds = if scope == Scope::All { 0..24 } else { 0..6 };
            for seed in seeds {
                let seed = seed * 7919 + index as u64;
                let preset = random::roll(&camera, seed, scope, band);
                preset
                    .validate()
                    .unwrap_or_else(|error| panic!("{scope:?} {band} seed {seed}: {error}"));
                let text = toml::to_string(&preset).unwrap();
                let back: Preset = toml::from_str(&text).unwrap();
                assert_eq!(
                    back, preset,
                    "{scope:?} {band} seed {seed} round trip:\n{text}"
                );
                let frame = render(&camera, &preset, &scene);
                assert_eq!(frame.len(), (WIDTH * HEIGHT * 3) as usize);
                rolls += 1;
            }
        }
    }
    assert!(rolls >= 300, "{rolls} rolls rendered");
}

#[test]
fn section_rolls_validate_and_render_in_every_band() {
    let camera = camera();
    let scene = scene();
    for section in Section::ALL {
        for band in Band::ALL {
            for seed in 0..4 {
                let preset =
                    random::roll_section(&Preset::new("a520"), &camera, section, band, seed);
                assert!(
                    section.is_set(&preset),
                    "{section} {band} seed {seed} set nothing"
                );
                preset
                    .validate()
                    .unwrap_or_else(|error| panic!("{section} {band} seed {seed}: {error}"));
                render(&camera, &preset, &scene);
            }
        }
    }
}

/// Collects the paths of `value`'s leaves into `keys`.
///
/// A list of tables shares its fields' keys (`bend.memory.faults.pin`); an array of
/// numbers is one key if the table has a range for it whole, else one key per element.
fn leaves(prefix: &str, value: &toml::Value, whole: &BTreeSet<&str>, keys: &mut BTreeSet<String>) {
    match value {
        toml::Value::Table(table) => {
            for (name, child) in table {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                leaves(&path, child, whole, keys);
            }
        }
        toml::Value::Array(items) if items.iter().all(toml::Value::is_table) => {
            for item in items {
                leaves(prefix, item, whole, keys);
            }
        }
        toml::Value::Array(items) if !whole.contains(prefix) => {
            for index in 0..items.len() {
                keys.insert(format!("{prefix}[{index}]"));
            }
        }
        _ => {
            keys.insert(prefix.to_owned());
        }
    }
}

/// A preset with every section and every optional field set, written field by field.
///
/// Struct literals name every field, so a field added to a section fails to compile
/// here until the test sets it.
#[expect(
    clippy::too_many_lines,
    reason = "one literal per section, every field named"
)]
fn full_preset() -> Preset {
    let mut preset = Preset::new("a520");
    preset.readout.jpeg = Some(vcb_core::codec::Quality::Normal);
    preset.sensor = Some(SensorOverride {
        exposure_s: Some(0.01),
    });
    preset.bend.bus = Some(BusBend {
        source_pins: vec![9],
        target: vcb_core::bus::Target::Pin(10),
        function: vcb_core::bus::Function::Invert,
        cap_uf: 1.0,
        pot_kohm: 0.5,
        pot_node: vcb_core::bus::PotNode::S,
        series_ohm: 10.0,
        common_bus: true,
    });
    preset.bend.clocks = Some(ClockBend {
        cte: Some(0.999),
        v_pulse_drop_hz: 1.0,
        v_stall_lines: 2.0,
        h_glitch_hz: 1.0,
        h_shift_frac: 0.1,
    });
    preset.bend.afe = Some(AfeBend {
        inject: Some(vcb_core::afe::Inject {
            wave: vcb_core::afe::Wave::Saw,
            freq_hz: 100.0,
            amplitude_v: 0.01,
            phase_skew: 0.01,
        }),
        gain_mod: Some(vcb_core::afe::GainMod {
            wave: vcb_core::afe::Wave::Sine,
            freq_hz: 10.0,
            depth: 0.1,
            phase_skew: 0.01,
        }),
        cds_lag_px: 2.0,
        cds_mix: 0.5,
    });
    preset.bend.optics = Some(OpticsBend {
        ir_cut_pulled_frac: 0.5,
        nir_weights: [0.5, 0.4, 0.1],
        foliage_nir: 1.0,
        nir_scale: 1.0,
        lateral_ca_frac: Some([0.003, -0.003]),
        decentre_frac: [0.1, 0.1],
    });
    preset.bend.sensor = Some(SensorBend {
        temperature_c: Some(60.0),
        substrate_v: Some(12.5),
        dead_columns_per_mpix: 1.0,
        hot_columns_per_mpix: 1.0,
        trap_columns_per_mpix: 1.0,
        trap_capacity_e: Some(1000.0),
        dead_clusters_per_mpix: 1.0,
        hot_clusters_per_mpix: 1.0,
    });
    preset.bend.rail = Some(RailBend {
        load_ma: 10.0,
        spike_ma: 10.0,
        spike_hz: 1.0,
        spike_ms: 1.0,
        ripple_mv: 10.0,
        ripple_hz: 10.0,
        source_ohm: Some(1.0),
    });
    preset.bend.clock = Some(ReclockBend {
        osc_mhz: 27.0,
        drift_ppm: 10.0,
        drift_hz: 1.0,
        ppm_per_v: 100.0,
        hd_lock_px: 1.0,
    });
    preset.bend.memory = Some(MemoryBend {
        faults: vec![AddressFault {
            pin: 3,
            kind: FaultKind::Bridge,
            with: Some(4),
            on_frac: Some(0.5),
            switch_hz: Some(2.0),
        }],
        data_faults: vec![DataFault {
            pin: 3,
            kind: FaultKind::Bridge,
            with: Some(4),
            on_frac: Some(0.5),
            switch_hz: Some(2.0),
        }],
        temperature_c: Some(40.0),
        reaches_jpeg: true,
    });
    preset.bend.reset = Some(ResetBend {
        drop_hz: 10.0,
        hold_px: 4.0,
        reset_frac: 0.9,
    });
    preset.bend.serial = Some(SerialBend { bit_error: 0.01 });
    preset.bend.leak = Some(LeakBend {
        edge: vcb_core::preset::Edge::Top,
        radiance: 0.5,
        spread_frac: 0.3,
        colour: [1.0, 0.5, 0.5],
        nir: 1.0,
    });
    preset.isp = Some(IspOverride {
        wb: Some(vcb_core::isp::WbMode::Auto),
        wb_tau_s: Some(0.5),
        wb_r_gain: Some(2.0),
        wb_b_gain: Some(1.5),
        xyz_to_cam: Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
        tone_contrast: Some(1.0),
        tone_toe: Some(0.01),
        tone_shoulder: Some(0.1),
        chroma_nr_frac: Some(0.001),
        luma_nr_frac: Some(0.001),
        sharpen_radius_frac: Some(0.001),
        sharpen_gain: Some(0.5),
        ae_target: Some(0.2),
        ae_mode: Some(vcb_core::isp::AeMode::Scene),
        ae_tau_s: Some(0.3),
        cfa_phase: Some([1, 0]),
    });
    preset
}

/// Keys of the preset file that no section of the roller holds, with the reason.
const OUTSIDE: [(&str, &str); 9] = [
    ("camera", "names the camera"),
    ("description", "written by the roller from what it rolled"),
    ("seed", "the roll's seed, kept by family and section rolls"),
    ("readout.mode", "the readout, not a bend"),
    ("readout.resolution", "the readout, not a bend"),
    ("readout.orientation", "the readout, not a bend"),
    ("scene.headroom", "how the input maps to light, not a bend"),
    (
        "scene.shoulder_start",
        "how the input maps to light, not a bend",
    ),
    (
        "isp.xyz_to_cam",
        "a matrix without a knob, which the roller leaves alone",
    ),
];

#[test]
fn the_table_covers_every_field_the_preset_file_holds() {
    let camera = camera();
    let ranges = random::Ranges::new(&camera);
    let whole: BTreeSet<&str> = ranges
        .iter()
        .filter(|range| matches!(range.kind(), Kind::Choices(_)))
        .map(random::Range::key)
        .collect();
    let value = toml::Value::try_from(full_preset()).unwrap();
    let mut file = BTreeSet::new();
    leaves("", &value, &whole, &mut file);
    let outside = |key: &str| {
        OUTSIDE
            .iter()
            .any(|&(field, _)| key == field || key.starts_with(&format!("{field}[")))
    };
    let file: BTreeSet<&str> = file
        .iter()
        .map(String::as_str)
        .filter(|key| !outside(key))
        .collect();
    let table: BTreeSet<&str> = ranges.iter().map(random::Range::key).collect();
    let missing: Vec<&&str> = file.difference(&table).collect();
    let stray: Vec<&&str> = table.difference(&file).collect();
    assert!(missing.is_empty(), "fields without a range: {missing:?}");
    assert!(stray.is_empty(), "ranges without a field: {stray:?}");
    assert_eq!(table.len(), ranges.len(), "every key appears once");
}

#[test]
fn every_range_is_consistent() {
    let camera = camera();
    for range in &random::Ranges::new(&camera) {
        let key = range.key();
        match range.kind() {
            Kind::Number(number) => {
                assert!(number.min <= number.max, "{range}");
                for value in [number.clean, number.destroyed, number.default] {
                    assert!(number.contains(value), "{key}: {value} outside {range}");
                }
                match number.scale {
                    Scale::Linear => {}
                    Scale::Log { smallest } | Scale::LogLoss { smallest } => {
                        assert!(
                            smallest > 0.0,
                            "{key}: a logarithmic knob needs a smallest step"
                        );
                    }
                }
            }
            Kind::Choices(choices) => {
                assert!(!choices.items.is_empty(), "{key} has settings");
                assert!(
                    choices
                        .items
                        .iter()
                        .all(|c| c.clean >= 0.0 && c.destroyed >= 0.0),
                    "{key}: weights are not negative"
                );
                assert!(
                    choices.items.iter().any(|c| c.clean > 0.0)
                        && choices.items.iter().any(|c| c.destroyed > 0.0),
                    "{key}: some setting has weight at either end"
                );
                assert!(
                    choices
                        .default
                        .is_none_or(|index| index < choices.items.len())
                );
                assert!(choices.clean_count >= 1 && choices.clean_count <= choices.destroyed_count);
                assert!(choices.destroyed_count <= choices.items.len());
            }
            Kind::Switch(switch) => {
                assert!((0.0..=1.0).contains(&switch.clean), "{key}");
                assert!((0.0..=1.0).contains(&switch.destroyed), "{key}");
            }
        }
    }
}

#[test]
fn a_family_roll_leaves_every_other_section_and_the_seed() {
    let camera = camera();
    for band in BANDS {
        let base = every_section(&camera, band);
        for (index, family) in Family::ALL.into_iter().enumerate() {
            let seed = 77 + index as u64;
            let next = random::roll_family(&base, &camera, family, band, seed);
            assert_eq!(
                without(&next, family.sections()),
                without(&base, family.sections()),
                "{family} {band} changed another section"
            );
            assert_eq!(next.seed, base.seed);
            assert_eq!(next.description, base.description);
            assert!(
                family
                    .sections()
                    .iter()
                    .any(|section| section.is_set(&next)),
                "{family} {band} rolled none of its sections"
            );
            assert_eq!(
                toml::to_string(&without(&next, family.sections())).unwrap(),
                toml::to_string(&without(&base, family.sections())).unwrap()
            );
        }
    }
}

#[test]
fn a_section_roll_leaves_every_other_byte() {
    let camera = camera();
    let base = random::roll(&camera, 5, Scope::All, Band::Wrecked);
    for section in Section::ALL {
        for seed in 0..3 {
            let next = random::roll_section(&base, &camera, section, Band::Broken, seed);
            assert!(section.is_set(&next), "{section} seed {seed}");
            assert_eq!(
                toml::to_string(&random::clear(&next, section)).unwrap(),
                toml::to_string(&random::clear(&base, section)).unwrap(),
                "{section} changed another byte"
            );
        }
    }
}

/// A processor roll keeps a colour matrix the preset writes, which no roll sets.
#[test]
fn a_processor_roll_keeps_the_presets_colour_matrix() {
    let camera = camera();
    let matrix = [[0.9, 0.1, 0.0], [-0.2, 1.1, 0.1], [0.0, -0.1, 1.1]];
    let mut base = random::roll(&camera, 5, Scope::All, Band::Broken);
    base.isp = Some(IspOverride {
        xyz_to_cam: Some(matrix),
        tone_contrast: Some(1.3),
        ..IspOverride::default()
    });
    for band in BANDS {
        for seed in 0..12 {
            let rolled = [
                random::roll_section(&base, &camera, Section::Processor, band, seed),
                random::roll_family(&base, &camera, Family::Processor, band, seed),
            ];
            for next in rolled {
                assert_eq!(
                    next.isp.as_ref().and_then(|isp| isp.xyz_to_cam),
                    Some(matrix),
                    "{band} seed {seed} kept the colour matrix"
                );
                next.validate().expect("validates");
            }
        }
    }
}

#[test]
fn clearing_a_section_restores_the_camera_there() {
    let camera = camera();
    let full = every_section(&camera, Band::Broken);
    for section in Section::ALL {
        assert!(section.is_set(&full), "{section}");
        let cleared = random::clear(&full, section);
        assert!(!section.is_set(&cleared), "{section}");
    }
    assert_eq!(without(&full, &Section::ALL), Preset::new("a520"));
}

#[test]
fn no_roll_exceeds_the_compounding_cap() {
    let camera = camera();
    let caps = [
        (Band::Gentle, 1),
        (Band::Broken, 2),
        (Band::Wrecked, 3),
        (Band::Explore, 3),
    ];
    let mut most = BTreeMap::new();
    for (band, cap) in caps {
        for scope in scopes() {
            for seed in 0..40 {
                let preset = random::roll(&camera, seed, scope, band);
                let count = compounding(&preset);
                assert!(
                    count <= cap,
                    "{scope:?} {band} seed {seed}: {count} compounding sections"
                );
                let entry = most.entry(band.name()).or_insert(0);
                *entry = count.max(*entry);
            }
        }
    }
    assert_eq!(most["wrecked"], 3, "wrecked rolls reach the cap");
}

#[test]
fn rolls_grow_from_gentle_to_wrecked() {
    let camera = camera();
    let scene = scene();
    let clean = render(&camera, &Preset::new("a520"), &scene);
    let mut distances = Vec::new();
    let mut sections = Vec::new();
    for band in BANDS {
        let mut distance = 0.0;
        let mut count = 0;
        let rolls = 32;
        for seed in 0..rolls {
            let preset = random::roll(&camera, 300 + seed, Scope::All, band);
            let frame = render(&camera, &preset, &scene);
            let total: u64 = frame
                .iter()
                .zip(&clean)
                .map(|(&a, &b)| u64::from(a.abs_diff(b)))
                .sum();
            distance += total as f64 / frame.len() as f64;
            count += Section::ALL.iter().filter(|s| s.is_set(&preset)).count();
        }
        distances.push(distance / rolls as f64);
        sections.push(count as f64 / rolls as f64);
    }
    println!("mean distance from the clean camera: {distances:?}; sections: {sections:?}");
    assert!(
        distances[0] < distances[1] && distances[1] < distances[2],
        "{distances:?}"
    );
    assert!(
        sections[0] < sections[1] && sections[1] < sections[2],
        "{sections:?}"
    );
    assert!(
        distances[0] > 1.0,
        "a gentle roll changes the picture: {distances:?}"
    );
}

/// The position of `value` from the clean end (0) to the destroyed end (1) of `number`.
fn position(number: &Number, value: f64) -> f64 {
    let transform = |v: f64| match number.scale {
        Scale::Linear => v,
        Scale::Log { smallest } => vcb_core::math::log2(v.max(smallest)),
        Scale::LogLoss { smallest } => vcb_core::math::log2((1.0 - v).max(smallest)),
    };
    let (clean, destroyed) = (transform(number.clean), transform(number.destroyed));
    (transform(value) - clean) / (destroyed - clean)
}

/// Reads one value from a preset, if the section holds it.
type Reader = fn(&Preset) -> Option<f64>;

#[test]
fn values_follow_the_severity_along_their_curves() {
    let camera = camera();
    let ranges = random::Ranges::new(&camera);
    // Fields whose value follows the severity, and where the preset holds it.
    let fields: [(&str, Reader); 6] = [
        ("bend.clocks.h_glitch_hz", |p| {
            p.bend
                .clocks
                .as_ref()
                .map(|c| c.h_glitch_hz)
                .filter(|&v| v > 0.0)
        }),
        ("bend.rail.ripple_mv", |p| {
            p.bend.rail.as_ref().map(|r| r.ripple_mv)
        }),
        ("bend.reset.drop_hz", |p| {
            p.bend
                .reset
                .as_ref()
                .map(|r| r.drop_hz)
                .filter(|&v| v > 0.0)
        }),
        ("bend.serial.bit_error", |p| {
            p.bend.serial.map(|s| s.bit_error)
        }),
        ("bend.leak.radiance", |p| p.bend.leak.map(|l| l.radiance)),
        // A free-running reclock's drift follows its range; a held one's is sized from
        // its window instead, so the slip against the window follows the severity.
        ("bend.clock.drift_ppm", |p| {
            p.bend
                .clock
                .filter(|c| c.hd_lock_px == 0.0)
                .map(|c| c.drift_ppm)
        }),
    ];
    for (key, read) in fields {
        let number = ranges.get(key).and_then(random::Range::number).unwrap();
        let section = ranges.get(key).unwrap().section();
        let mut means = Vec::new();
        for band in BANDS {
            let values: Vec<f64> = (0..24)
                .filter_map(|seed| {
                    read(&random::roll_section(
                        &Preset::new("a520"),
                        &camera,
                        section,
                        band,
                        seed,
                    ))
                })
                .map(|value| position(number, value))
                .collect();
            assert!(!values.is_empty(), "{key} {band}");
            let reach = band.span();
            for &t in &values {
                assert!(
                    t >= reach[0] - 0.15 && t <= reach[1] + 0.15,
                    "{key} {band}: position {t} far outside the band"
                );
            }
            means.push(values.iter().sum::<f64>() / values.len() as f64);
        }
        assert!(
            means[0] < means[1] && means[1] < means[2],
            "{key}: {means:?}"
        );
    }
}

/// A shipped preset's description opens with a phrase, not a rolled name.
///
/// A re-roll of part of a preset writes its description anew under the preset's rolled
/// name; a hand-written opening such as "The camera as built" would describe a bent
/// camera as unbent.
#[test]
fn a_hand_written_description_holds_no_rolled_name() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../presets");
    let mut shipped = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let preset: Preset = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(preset.description.is_some(), "{}", path.display());
        assert_eq!(
            random::name(&preset),
            None,
            "{} opens with a phrase, not a name",
            path.display()
        );
        shipped += 1;
    }
    assert!(shipped >= 35, "{shipped} shipped presets");
}

#[test]
fn names_and_descriptions_are_valid_and_vary() {
    let camera = camera();
    let mut across = BTreeMap::new();
    for band in Band::ALL {
        let mut names = BTreeSet::new();
        let mut descriptions = BTreeSet::new();
        for seed in 0..60 {
            let preset = random::roll(&camera, seed, Scope::All, band);
            let description = preset.description.as_deref().expect("a description");
            assert!(description.chars().count() <= 200, "{description}");
            assert!(!description.chars().any(char::is_control), "{description}");
            let name = random::name(&preset).expect("a name");
            assert_eq!(name.split_whitespace().count(), 2, "two words: {name}");
            assert!(description.starts_with(name) && description.len() > name.len() + 4);
            let stem = random::file_stem(&preset).unwrap();
            assert!(stem.starts_with("a520-"), "{stem}");
            assert!(
                stem.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{stem}"
            );
            names.insert(name.to_owned());
            descriptions.insert(description.to_owned());
            across
                .entry(seed)
                .or_insert_with(BTreeSet::new)
                .insert(name.to_owned());
        }
        assert!(
            names.len() >= 55,
            "{band}: {} distinct names of 60",
            names.len()
        );
        assert!(
            descriptions.len() >= 58,
            "{band}: {} distinct descriptions",
            descriptions.len()
        );
    }
    // A seed keeps its camera across the bands, its adjective telling how badly bent.
    let nouns = |names: &BTreeSet<String>| -> BTreeSet<String> {
        names
            .iter()
            .map(|name| name.split_whitespace().nth(1).unwrap().to_owned())
            .collect()
    };
    assert!(across.values().all(|names| nouns(names).len() == 1));
    assert!(across.values().any(|names| names.len() >= 3));
}

#[test]
fn a_description_fits_every_section() {
    let full = full_preset();
    let line = random::describe(&full, "Mangled Memory-99");
    assert!(line.starts_with("Mangled Memory-99: "), "{line}");
    assert!(
        line.chars().count() <= 200,
        "{} characters: {line}",
        line.chars().count()
    );
    assert!(line.ends_with('.'));
    let mut preset = full;
    preset.description = Some(line);
    preset.validate().unwrap();
}

#[test]
fn rolls_reach_every_section_and_story() {
    let camera = camera();
    let mut sections = BTreeSet::new();
    let mut stories = BTreeSet::new();
    for seed in 0..400 {
        let preset = random::roll(&camera, seed, Scope::All, Band::Explore);
        sections.extend(
            Section::ALL
                .iter()
                .filter(|s| s.is_set(&preset))
                .map(|s| s.name()),
        );
        stories.insert(random::story(seed, Band::Explore));
    }
    assert_eq!(sections.len(), Section::ALL.len(), "{sections:?}");
    assert_eq!(stories.len(), random::STORIES.len(), "{stories:?}");
}

#[test]
fn a_rolled_rail_crosses_the_lockout_and_stays_above_the_brownout() {
    let camera = camera();
    let power = &camera.power;
    let mut spikes = 0;
    for band in Band::ALL {
        for seed in 0..300 {
            let preset =
                random::roll_section(&Preset::new("a520"), &camera, Section::Rail, band, seed);
            let rail = preset.bend.rail.expect("a rail");
            let source = rail.source_ohm.unwrap_or(power.source_ohm);
            // The ripple's trough under the steady sag, then a spike on it.
            let trough = power.rail_v - (rail.load_ma * source + rail.ripple_mv) * 1e-3;
            let lowest = trough - rail.spike_ma * source * 1e-3;
            assert!(
                trough < power.afe_uvlo_v,
                "{band} seed {seed}: the trough {trough} V stays above the lockout"
            );
            assert!(
                lowest > power.dsp_brownout_v,
                "{band} seed {seed}: a spike takes the rail to {lowest} V"
            );
            spikes += usize::from(rail.spike_ma > 0.0 && rail.spike_hz > 0.0);
        }
    }
    assert!(spikes > 200, "{spikes} of 1200 rails have spikes");
}

#[test]
fn a_gentle_reclock_runs_free_and_one_on_a_bent_rail_holds() {
    let camera = camera();
    for seed in 0..100 {
        let preset = random::roll_section(
            &Preset::new("a520"),
            &camera,
            Section::Clock,
            Band::Gentle,
            seed,
        );
        let clock = preset.bend.clock.expect("a reclock");
        assert_eq!(clock.hd_lock_px, 0.0, "gentle seed {seed} holds its lines");
        assert!(clock.drift_ppm > 0.0, "gentle seed {seed} does not wander");
    }
    let nominal = camera.still.pixel_clock_hz * 1e-6;
    for band in BANDS {
        for seed in 0..60 {
            let railed =
                random::roll_section(&Preset::new("a520"), &camera, Section::Rail, band, seed);
            let preset = random::roll_section(&railed, &camera, Section::Clock, band, seed);
            let (rail, clock) = (preset.bend.rail.unwrap(), preset.bend.clock.unwrap());
            assert!(
                clock.hd_lock_px > 0.0,
                "{band} seed {seed} runs free on a rail"
            );
            // Trimmed to the sagging rail's mean: what remains is the roll's own detune.
            let sag_ppm = clock.ppm_per_v * rail.load_ma * rail.source_ohm.unwrap() * 1e-3;
            let detune_ppm = (clock.osc_mhz / nominal - 1.0) * 1e6 - sag_ppm;
            assert!(
                detune_ppm.abs() < 45.0,
                "{band} seed {seed}: {detune_ppm} ppm off the sagging rail's mean"
            );
        }
    }
}

#[test]
fn a_bus_roll_bridges_other_pins_and_keeps_its_gates_off_the_top_bits() {
    let camera = camera();
    let top = camera.adc.bits - 1;
    let mut gates = 0;
    for band in Band::ALL {
        for seed in 0..200 {
            let preset =
                random::roll_section(&Preset::new("a520"), &camera, Section::Bus, band, seed);
            let bus = preset.bend.bus.expect("a bus bend");
            if let Target::Pin(pin) = bus.target {
                assert!(
                    !bus.source_pins.contains(&pin),
                    "{band} seed {seed}: D{pin} bridged into itself"
                );
            }
            if bus.function != Function::Bypass {
                gates += 1;
                assert!(
                    !matches!(bus.target, Target::Pin(pin) if pin + 2 > top),
                    "{band} seed {seed}: a gate drives {}",
                    bus.target
                );
                assert!(
                    !bus.common_bus,
                    "{band} seed {seed}: a gate on a common bus"
                );
            }
        }
    }
    assert!(gates > 100, "{gates} gates in 800 rolls");
}

#[test]
fn a_description_names_each_part_once() {
    let camera = camera();
    let parts = [
        "ir-cut filter",
        "lens",
        "light leak",
        "sensor",
        "readout clocks",
        "reset gate",
        "afe",
        "serial link",
        "rail",
        "pixel clock",
        "memory",
    ];
    for band in Band::ALL {
        for seed in 0..200 {
            let preset = random::roll(&camera, seed, Scope::All, band);
            let line = preset.description.unwrap().to_lowercase();
            for part in parts {
                assert!(
                    line.matches(part).count() <= 1,
                    "{band} seed {seed} names {part:?} twice: {line}"
                );
            }
        }
    }
}

#[test]
fn a_lens_roll_leaves_the_ir_cut_filter_in_place() {
    let camera = camera();
    let mut lens_only = 0;
    for band in Band::ALL {
        for seed in 0..40 {
            let preset =
                random::roll_section(&Preset::new("a520"), &camera, Section::Optics, band, seed);
            let optics = preset.bend.optics.unwrap();
            let lens = optics.lateral_ca_frac.is_some();
            // The section's default pulls the filter; a roll that wants the lens alone sets 0.
            assert!(
                optics.ir_cut_pulled_frac > 0.0 || lens,
                "{band} seed {seed}: an optics roll that does nothing"
            );
            if lens && optics.ir_cut_pulled_frac == 0.0 {
                lens_only += 1;
            }
        }
    }
    assert!(lens_only > 0, "some optics rolls bend only the lens");
}

#[test]
fn ranges_follow_the_camera() {
    let mut camera = camera();
    camera.sensor.substrate_v = 10.0;
    camera.memory.row_bits = 10;
    camera.memory.column_bits = 9;
    let ranges = random::Ranges::new(&camera);
    let bias = ranges
        .get("bend.sensor.substrate_v")
        .and_then(random::Range::number)
        .unwrap();
    let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
    assert!(
        close(bias.min, 6.0) && close(bias.default, 10.0) && close(bias.max, 14.0),
        "{bias:?}"
    );
    let address = ranges
        .get("bend.memory.faults.pin")
        .and_then(random::Range::choices)
        .unwrap();
    assert_eq!(
        address.items.len(),
        10,
        "pins a0 to a9 of a chip with 10 row bits"
    );
    for seed in 0..20 {
        let preset = random::roll_section(
            &Preset::new("a520"),
            &camera,
            Section::Memory,
            Band::Wrecked,
            seed,
        );
        let memory = preset.bend.memory.unwrap();
        assert!(
            memory
                .faults
                .iter()
                .all(|fault| fault.pin < 10 && fault.with.is_none_or(|p| p < 10))
        );
    }
}

#[test]
fn names_parse_and_print_alike() {
    for band in Band::ALL {
        assert_eq!(band.name().parse::<Band>().unwrap(), band);
        assert_eq!(band.to_string(), band.name());
        let [low, high] = band.span();
        assert!(0.0 <= low && low < high && high <= 1.0);
    }
    for family in Family::ALL {
        assert_eq!(family.name().parse::<Family>().unwrap(), family);
        assert!(
            family
                .sections()
                .iter()
                .all(|section| section.family() == family)
        );
    }
    for section in Section::ALL {
        assert_eq!(section.name().parse::<Section>().unwrap(), section);
        assert!(section.family().sections().contains(&section));
    }
    let melt = "melt".parse::<Family>().unwrap_err();
    assert!(melt.to_string().contains("optics"), "{melt}");
    let shorted = "shorted".parse::<Band>().unwrap_err();
    assert!(shorted.to_string().contains("wrecked"), "{shorted}");
    let families: usize = Family::ALL
        .iter()
        .map(|family| family.sections().len())
        .sum();
    assert_eq!(families, Section::ALL.len(), "every section has one family");
}

#[test]
fn a_range_interpolates_in_its_scale() {
    let linear = Number {
        min: 0.0,
        max: 10.0,
        scale: Scale::Linear,
        clean: 2.0,
        destroyed: 8.0,
        default: 0.0,
    };
    assert!((linear.at(0.5) - 5.0).abs() < 1e-12);
    assert!((linear.at(2.0) - 10.0).abs() < 1e-12, "clamped to the knob");
    let log = Number {
        scale: Scale::Log { smallest: 0.01 },
        clean: 0.1,
        destroyed: 10.0,
        max: 100.0,
        ..linear
    };
    assert!(
        (log.at(0.5) - 1.0).abs() < 1e-9,
        "geometric midpoint: {}",
        log.at(0.5)
    );
    let loss = Number {
        min: 0.9,
        max: 1.0,
        scale: Scale::LogLoss { smallest: 1e-7 },
        clean: 0.9999,
        destroyed: 0.99,
        default: 0.99999,
    };
    assert!(
        (loss.at(0.5) - 0.999).abs() < 1e-9,
        "a loss of 0.1 %: {}",
        loss.at(0.5)
    );
    let mut previous = f64::NEG_INFINITY;
    for step in 0..=10 {
        let value = log.at(f64::from(step) / 10.0);
        assert!(value > previous);
        previous = value;
    }
}

#[test]
fn rolled_hands_validate_and_lie_within_their_ranges() {
    let ranges = Ranges::new(&camera());
    let drift = ranges.drift();
    for band in Band::ALL {
        for seed in 1..=200 {
            let hands = random::roll_drift(seed, band);
            assert_eq!(hands, random::roll_drift(seed, band), "{band} {seed}");
            for (field, number, value) in [
                ("wander_frac", drift.wander_frac, hands.wander_frac),
                ("speed_hz", drift.speed_hz, hands.speed_hz),
                ("jog_hz", drift.jog_hz, hands.jog_hz),
            ] {
                assert!(number.contains(value), "{band} {seed}: {field} = {value}");
            }
            let mut preset = Preset::new("a520");
            preset.drift = Some(hands);
            preset
                .validate()
                .unwrap_or_else(|error| panic!("{band} {seed}: {error}"));
            assert!(!hands.is_inert(), "{band} {seed}: rolled hands move");
        }
    }
    assert_ne!(
        random::roll_drift(1, Band::Broken),
        random::roll_drift(2, Band::Broken),
        "another seed, other hands"
    );
}

#[test]
fn rolled_hands_wander_further_the_worse_the_band_and_jog_rarely() {
    let rolls = 400;
    let mut wander = Vec::new();
    let mut speed = Vec::new();
    let mut jogging = Vec::new();
    for band in BANDS {
        let hands: Vec<_> = (1..=rolls)
            .map(|seed| random::roll_drift(seed, band))
            .collect();
        wander.push(hands.iter().map(|hands| hands.wander_frac).sum::<f64>() / rolls as f64);
        let jogs: Vec<f64> = hands
            .iter()
            .map(|hands| hands.jog_hz)
            .filter(|&jog_hz| jog_hz > 0.0)
            .collect();
        jogging.push(jogs.len() as f64 / rolls as f64);
        // A jog turns a bend into another, so even a wrecked camera's come seconds apart.
        let fastest = jogs.iter().copied().fold(0.0, f64::max);
        assert!(fastest <= 0.2, "{band}: a jog every {} s", 1.0 / fastest);
        // A gentle hand rests on a knob, a wrecked one fidgets; none trembles fast enough
        // to flip a stepping bend every few frames.
        let speeds: BTreeSet<u64> = hands
            .iter()
            .map(|hands| (hands.speed_hz * 100.0).round() as u64)
            .collect();
        assert!(speeds.len() > 5, "{band}: speeds {speeds:?}");
        let fastest = hands.iter().map(|hands| hands.speed_hz).fold(0.0, f64::max);
        assert!(
            fastest <= 2.0,
            "{band}: a new heading every {} s",
            1.0 / fastest
        );
        speed.push(hands.iter().map(|hands| hands.speed_hz).sum::<f64>() / rolls as f64);
    }
    assert!(
        wander.windows(2).all(|pair| pair[0] < pair[1]),
        "the wander grows from gentle to wrecked: {wander:?}"
    );
    assert!(
        speed.windows(2).all(|pair| pair[0] < pair[1]),
        "the hands grow quicker from gentle to wrecked: {speed:?}"
    );
    assert!(
        jogging.windows(2).all(|pair| pair[0] < pair[1]),
        "jogs grow likelier from gentle to wrecked: {jogging:?}"
    );
    assert!(
        jogging.iter().all(|&share| share > 0.0 && share < 0.6),
        "most rolled hands only wander: {jogging:?}"
    );
}

#[test]
fn rolled_hands_move_the_knobs_of_a_rolled_camera() {
    let camera = camera();
    for seed in [3, 42, 977] {
        let mut preset = random::roll(&camera, seed, Scope::All, Band::Broken);
        let still = preset.clone();
        preset.drift = Some(random::roll_drift(seed, Band::Broken));
        assert_eq!(
            Preset {
                drift: None,
                ..preset.clone()
            },
            still,
            "the hands change nothing of the camera"
        );
        let mut hands = Hands::new(&camera, &preset);
        assert_eq!(hands.at(0.0), preset, "the take starts at the preset");
        let moved = (1..=20).any(|step| hands.at(f64::from(step) * 0.5).bend != preset.bend);
        assert!(moved, "seed {seed}: the hands move the camera's knobs");
    }
}
