//! The bender's hands during a video (`vcb_core::drift`) and the simulator's `drift_to`.
//!
//! A `[drift]` section reads, validates and round-trips; it is inert at time 0 and when
//! it moves nothing, byte for byte; the knobs wander smoothly within their ranges, each
//! on its own zero-mean track, the same at any frame rate and after any scrub; the
//! fields that are no knob hold still; jogs move one setting at a time and keep the
//! preset valid on the camera.

#![cfg(feature = "serde")]

use std::collections::BTreeMap;

use vcb_core::afe::{GainMod, Inject, Wave};
use vcb_core::bus::{Function, PotNode, Target};
use vcb_core::drift::{self, Hands};
use vcb_core::preset::{
    AddressFault, AfeBend, BusBend, ClockBend, DataFault, Drift, Edge, FaultKind, IspOverride,
    LeakBend, MemoryBend, OpticsBend, RailBend, ReclockBend, ResetBend, Resolution, SensorBend,
    SensorOverride, SerialBend,
};
use vcb_core::random::{Kind, Motion, Number, Ranges, Scale};
use vcb_core::{Camera, Preset, Reconfigured, Scene, Simulator, math};

/// Width of the synthetic scene.
const WIDTH: u32 = 48;

/// Height of the synthetic scene.
const HEIGHT: u32 = 36;

/// A reconfiguration that kept everything.
const KEPT: Reconfigured = Reconfigured::Kept {
    bus_reset: false,
    servo_reset: false,
};

fn camera() -> Camera {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cameras/a520.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A shipped preset with the sensor set to the scene's size.
fn shipped(name: &str) -> Preset {
    let path = format!("{}/../../presets/{name}.toml", env!("CARGO_MANIFEST_DIR"));
    let mut preset: Preset = toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    preset.readout.resolution = Resolution::MatchInput;
    preset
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

fn build(camera: &Camera, preset: &Preset) -> Simulator {
    Simulator::builder((camera.clone(), preset.clone()))
        .input_size(WIDTH, HEIGHT)
        .build()
        .unwrap()
}

/// Renders `frames` frames of a video at `fps`, moving the knobs before each.
fn video(camera: &Camera, preset: &Preset, frames: u64, fps: f64) -> Vec<Vec<u8>> {
    let scene = scene();
    let mut sim = build(camera, preset);
    (0..frames)
        .map(|index| {
            sim.drift_to(index as f64 / fps).unwrap();
            sim.frame(&scene, index).rgb().to_vec()
        })
        .collect()
}

/// `preset` with hands that wander `wander_frac` at `speed_hz` and jog at `jog_hz`.
fn with_drift(preset: &Preset, wander_frac: f64, speed_hz: f64, jog_hz: f64) -> Preset {
    let mut preset = preset.clone();
    preset.drift = Some(Drift {
        wander_frac,
        speed_hz,
        jog_hz,
    });
    preset
}

/// A preset with every section and every optional field set, each number away from zero.
///
/// Struct literals name every field, so a field added to a section fails to compile
/// here until the test sets it.
#[expect(
    clippy::too_many_lines,
    reason = "one literal per section, every field named"
)]
fn full_preset() -> Preset {
    let mut preset = Preset::new("a520");
    preset.seed = 23;
    preset.readout.resolution = Resolution::MatchInput;
    preset.readout.jpeg = Some(vcb_core::codec::Quality::Fine);
    preset.sensor = Some(SensorOverride {
        exposure_s: Some(0.008),
    });
    preset.bend.bus = Some(BusBend {
        source_pins: vec![10, 9],
        target: Target::Pin(11),
        function: Function::Invert,
        cap_uf: 1.0,
        pot_kohm: 0.5,
        pot_node: PotNode::F,
        series_ohm: 10.0,
        common_bus: false,
    });
    preset.bend.clocks = Some(ClockBend {
        cte: Some(0.999),
        v_pulse_drop_hz: 5.0,
        v_stall_lines: 6.0,
        h_glitch_hz: 30.0,
        h_shift_frac: 0.1,
    });
    preset.bend.afe = Some(AfeBend {
        inject: Some(Inject {
            wave: Wave::Saw,
            freq_hz: 1000.0,
            amplitude_v: 0.02,
            phase_skew: 0.01,
        }),
        gain_mod: Some(GainMod {
            wave: Wave::Sine,
            freq_hz: 60.0,
            depth: 0.1,
            phase_skew: 0.01,
        }),
        cds_lag_px: 6.0,
        cds_mix: 0.5,
    });
    preset.bend.optics = Some(OpticsBend {
        ir_cut_pulled_frac: 0.5,
        nir_weights: [0.5, 0.4, 0.1],
        foliage_nir: 3.0,
        nir_scale: 1.2,
        lateral_ca_frac: Some([0.004, -0.004]),
        decentre_frac: [0.3, 0.2],
    });
    preset.bend.sensor = Some(SensorBend {
        temperature_c: Some(80.0),
        substrate_v: Some(12.5),
        dead_columns_per_mpix: 1.0,
        hot_columns_per_mpix: 1.0,
        trap_columns_per_mpix: 1.0,
        trap_capacity_e: Some(5000.0),
        dead_clusters_per_mpix: 1.0,
        hot_clusters_per_mpix: 1.0,
    });
    preset.bend.rail = Some(RailBend {
        load_ma: 100.0,
        spike_ma: 80.0,
        spike_hz: 10.0,
        spike_ms: 1.0,
        ripple_mv: 380.0,
        ripple_hz: 8.0,
        source_ohm: Some(1.5),
    });
    preset.bend.clock = Some(ReclockBend {
        osc_mhz: 27.0002,
        drift_ppm: 400.0,
        drift_hz: 3.0,
        ppm_per_v: 100.0,
        hd_lock_px: 1.5,
    });
    preset.bend.memory = Some(MemoryBend {
        faults: vec![
            AddressFault {
                pin: 10,
                kind: FaultKind::High,
                with: None,
                on_frac: Some(0.3),
                switch_hz: Some(4.0),
            },
            AddressFault {
                pin: 3,
                kind: FaultKind::Bridge,
                with: Some(4),
                on_frac: Some(0.2),
                switch_hz: Some(6.0),
            },
        ],
        data_faults: vec![DataFault {
            pin: 6,
            kind: FaultKind::Low,
            with: None,
            on_frac: Some(0.4),
            switch_hz: Some(2.0),
        }],
        temperature_c: Some(60.0),
        reaches_jpeg: true,
    });
    preset.bend.reset = Some(ResetBend {
        drop_hz: 1000.0,
        hold_px: 50.0,
        reset_frac: 0.6,
    });
    preset.bend.serial = Some(SerialBend { bit_error: 0.01 });
    preset.bend.leak = Some(LeakBend {
        edge: Edge::Top,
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
        tone_contrast: Some(1.1),
        tone_toe: Some(0.01),
        tone_shoulder: Some(0.1),
        chroma_nr_frac: Some(0.001),
        luma_nr_frac: Some(0.001),
        sharpen_radius_frac: Some(0.001),
        sharpen_gain: Some(0.5),
        ae_target: Some(0.2),
        ae_mode: Some(vcb_core::isp::AeMode::Scene),
        ae_tau_s: Some(0.3),
        cfa_phase: Some([1, 1]),
    });
    preset
}

/// Collects the values of `value`'s leaves under their range table keys into `fields`.
///
/// A list of tables shares its fields' keys (`bend.memory.faults.pin`), its elements'
/// values following each other; an array of numbers is one key if the table has a
/// range for it whole, else one key per element.
fn collect(
    prefix: &str,
    value: &toml::Value,
    ranges: &Ranges,
    fields: &mut BTreeMap<String, Vec<toml::Value>>,
) {
    match value {
        toml::Value::Table(table) => {
            for (name, child) in table {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                collect(&path, child, ranges, fields);
            }
        }
        toml::Value::Array(items) if items.iter().all(toml::Value::is_table) => {
            for item in items {
                collect(prefix, item, ranges, fields);
            }
        }
        toml::Value::Array(items) if ranges.get(prefix).is_none() => {
            for (index, item) in items.iter().enumerate() {
                fields
                    .entry(format!("{prefix}[{index}]"))
                    .or_default()
                    .push(item.clone());
            }
        }
        _ => fields
            .entry(prefix.to_owned())
            .or_default()
            .push(value.clone()),
    }
}

/// The values of every field of `preset`, under their range table keys.
fn fields(preset: &Preset, ranges: &Ranges) -> BTreeMap<String, Vec<toml::Value>> {
    let mut fields = BTreeMap::new();
    collect(
        "",
        &toml::Value::try_from(preset).unwrap(),
        ranges,
        &mut fields,
    );
    fields
}

/// The value of `number` on its own scale: itself, its logarithm or that of its loss.
fn on_scale(number: &Number, value: f64) -> f64 {
    match number.scale {
        Scale::Linear => value,
        Scale::Log { smallest } => math::ln(value.max(smallest)),
        Scale::LogLoss { smallest } => math::ln((1.0 - value).max(smallest)),
    }
}

/// The working span of `number` on its own scale.
fn span(number: &Number) -> f64 {
    (on_scale(number, number.destroyed) - on_scale(number, number.clean)).abs()
}

/// How far `value` lies from `base` in working spans of `number`.
fn excursion(number: &Number, base: f64, value: f64) -> f64 {
    (on_scale(number, value) - on_scale(number, base)) / span(number)
}

#[test]
fn a_drift_section_reads_defaults_validates_and_round_trips() {
    let preset: Preset = toml::from_str("camera = \"a520\"\n[drift]\njog_hz = 0.2\n").unwrap();
    let drift = preset.drift.unwrap();
    assert_eq!(
        drift,
        Drift {
            jog_hz: 0.2,
            ..Drift::default()
        }
    );
    assert!(drift.wander_frac > 0.0 && drift.speed_hz > 0.0);
    preset.validate().unwrap();
    let text = toml::to_string(&preset).unwrap();
    assert!(text.contains("[drift]"), "{text}");
    assert_eq!(toml::from_str::<Preset>(&text).unwrap(), preset);
    assert!(
        !toml::to_string(&Preset::new("a520"))
            .unwrap()
            .contains("drift"),
        "a preset without hands writes no section"
    );
    let unknown = toml::from_str::<Preset>("camera = \"a520\"\n[drift]\namount = 0.1\n")
        .unwrap_err()
        .to_string();
    assert!(unknown.contains("amount"), "{unknown}");

    let refused = [
        ("wander_frac", -0.1),
        ("wander_frac", 1.5),
        ("speed_hz", 0.0),
        ("speed_hz", 11.0),
        ("jog_hz", -1.0),
        ("jog_hz", 20.0),
    ];
    for (field, value) in refused {
        let text = format!("camera = \"a520\"\n[drift]\n{field} = {value}\n");
        let error = toml::from_str::<Preset>(&text)
            .unwrap()
            .validate()
            .unwrap_err()
            .to_string();
        assert!(error.contains(&format!("drift.{field}")), "{error}");
    }
}

#[test]
fn the_drift_ranges_cover_the_section_and_its_validation() {
    let ranges = Ranges::new(&camera());
    let drift = ranges.drift();
    let fields = [
        ("wander_frac", drift.wander_frac),
        ("speed_hz", drift.speed_hz),
        ("jog_hz", drift.jog_hz),
    ];
    for (field, number) in fields {
        for value in [number.clean, number.destroyed, number.default] {
            assert!(number.contains(value), "{field}: {value}");
        }
        // The knob's ends are values the section accepts, and no further.
        for (value, valid) in [
            (number.min, true),
            (number.max, true),
            (number.max * 1.5, false),
        ] {
            let text = format!("camera = \"a520\"\n[drift]\n{field} = {value}\n");
            let preset: Preset = toml::from_str(&text).unwrap();
            let accepted = preset.validate().is_ok();
            assert_eq!(accepted, valid, "{field} = {value}");
        }
    }
    let Drift {
        wander_frac,
        speed_hz,
        jog_hz,
    } = Drift::default();
    assert_eq!(
        [wander_frac, speed_hz, jog_hz],
        [
            drift.wander_frac.default,
            drift.speed_hz.default,
            drift.jog_hz.default
        ]
    );
}

#[test]
fn the_take_starts_at_the_preset() {
    let camera = camera();
    let preset = with_drift(&full_preset(), 1.0, 2.0, 5.0);
    let mut hands = Hands::new(&camera, &preset);
    assert!(!hands.is_inert());
    assert_eq!(hands.at(0.0), preset, "time 0 is the preset, bit for bit");
    assert_eq!(
        hands.at(-3.0),
        preset,
        "a time before the take holds the preset"
    );
    assert_ne!(hands.at(1.0), preset);
    assert_eq!(drift::drifted(&camera, &preset, 0.0), preset);
}

#[test]
fn inert_hands_render_a_video_byte_identically() {
    let camera = camera();
    let base = shipped("a520-brownout");
    let plain = video(&camera, &base, 8, 10.0);
    for inert in [
        with_drift(&base, 0.0, 2.0, 0.0),
        with_drift(&base, 0.0, 0.01, 0.0),
    ] {
        assert!(Hands::new(&camera, &inert).is_inert());
        assert_eq!(video(&camera, &inert, 8, 10.0), plain);
    }
    // Moving hands start from the preset: the first frame is the still's.
    let moving = video(&camera, &with_drift(&base, 0.5, 3.0, 0.0), 8, 10.0);
    assert_eq!(moving[0], plain[0], "frame 0 is the preset itself");
    assert_ne!(moving[7], plain[7], "the hands have moved by frame 7");
}

#[test]
fn every_knob_wanders_and_every_other_field_holds_still() {
    let camera = camera();
    let ranges = Ranges::new(&camera);
    let base = with_drift(&full_preset(), 0.5, 1.0, 0.0);
    let before = fields(&base, &ranges);
    let mut hands = Hands::new(&camera, &base);
    for time_s in [2.5, 17.0, 61.3] {
        let held = hands.at(time_s);
        let after = fields(&held, &ranges);
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>(),
            "no field appears or vanishes"
        );
        for (key, values) in &before {
            let moved = &after[key];
            let motion = ranges.get(key).map(vcb_core::random::Range::motion);
            match motion {
                Some(Motion::Wander) => {
                    for (old, new) in values.iter().zip(moved) {
                        assert_ne!(old, new, "{key} wanders at {time_s} s");
                    }
                }
                Some(Motion::Fixed { reason }) => {
                    assert!(!reason.is_empty(), "{key} says why it holds still");
                    assert_eq!(values, moved, "{key} holds still: {reason}");
                }
                Some(Motion::Jog) | None => {
                    assert_eq!(values, moved, "{key} holds still without jogs");
                }
            }
        }
    }
    // Every number of the table is a knob or says why it is not.
    for range in &ranges {
        if let Kind::Number(_) = range.kind() {
            assert_ne!(range.motion(), Motion::Jog, "{}", range.key());
        }
    }
    let fixed: Vec<&str> = ranges
        .iter()
        .filter(|range| range.motion().is_fixed())
        .map(vcb_core::random::Range::key)
        .collect();
    for key in [
        "bend.sensor.dead_columns_per_mpix",
        "bend.sensor.trap_capacity_e",
        "bend.bus.cap_uf",
        "bend.optics.lateral_ca_frac[0]",
        "bend.leak.edge",
        "bend.memory.reaches_jpeg",
        "isp.wb",
        "readout.jpeg",
    ] {
        assert!(fixed.contains(&key), "{key} is no knob");
    }
}

#[test]
fn drift_never_patches_in_a_part() {
    let camera = camera();
    let mut base = Preset::new("a520");
    base.seed = 4;
    // A rail with ripple and no load, an injection without CDS lag, a centred lens.
    base.bend.rail = Some(RailBend {
        ripple_mv: 400.0,
        ripple_hz: 5.0,
        ..RailBend::default()
    });
    base.bend.afe = Some(AfeBend {
        inject: Some(Inject {
            wave: Wave::Square,
            freq_hz: 500.0,
            amplitude_v: 0.03,
            phase_skew: 0.0,
        }),
        ..AfeBend::default()
    });
    base.bend.optics = Some(OpticsBend {
        ir_cut_pulled_frac: 1.0,
        ..OpticsBend::default()
    });
    base.bend.sensor = Some(SensorBend {
        temperature_c: Some(110.0),
        ..SensorBend::default()
    });
    let base = with_drift(&base, 1.0, 2.0, 0.0);
    let mut hands = Hands::new(&camera, &base);
    for step in 1..200 {
        let held = hands.at(f64::from(step) * 0.37);
        let rail = held.bend.rail.unwrap();
        assert_eq!(
            (rail.load_ma, rail.spike_ma, rail.spike_hz),
            (0.0, 0.0, 0.0),
            "no load and no spikes appear"
        );
        assert!(
            rail.source_ohm.is_none(),
            "the camera's source stays the camera's"
        );
        let afe = held.bend.afe.as_ref().unwrap();
        assert!(afe.gain_mod.is_none());
        assert_eq!(afe.cds_lag_px, 0.0);
        assert_eq!(afe.inject.as_ref().unwrap().phase_skew, 0.0);
        let optics = held.bend.optics.unwrap();
        assert_eq!(optics.decentre_frac, [0.0, 0.0], "the lens stays centred");
        assert!(optics.lateral_ca_frac.is_none());
        let sensor = held.bend.sensor.unwrap();
        assert!(sensor.substrate_v.is_none());
        assert_eq!(sensor.dead_columns_per_mpix, 0.0);
        assert_eq!(
            held.bend.sections(),
            base.bend.sections(),
            "no section appears"
        );
    }
}

#[test]
fn wandering_knobs_stay_within_their_ranges_and_the_preset_resolves() {
    let camera = camera();
    let ranges = Ranges::new(&camera);
    let base = with_drift(&full_preset(), 1.0, 3.0, 0.0);
    let before = fields(&base, &ranges);
    let mut hands = Hands::new(&camera, &base);
    let mut sim = build(&camera, &base);
    for step in 0..400 {
        let time_s = f64::from(step) * 0.31;
        let held = hands.at(time_s);
        held.validate()
            .unwrap_or_else(|error| panic!("at {time_s} s: {error}"));
        if step % 20 == 0 {
            sim.set_preset(held.clone())
                .unwrap_or_else(|error| panic!("at {time_s} s: {error}"));
        }
        for (key, values) in fields(&held, &ranges) {
            let Some(number) = ranges.get(&key).and_then(vcb_core::random::Range::number) else {
                continue;
            };
            for (value, base) in values.iter().zip(&before[&key]) {
                let (value, base) = (value.as_float().unwrap(), base.as_float().unwrap());
                let (low, high) = (number.min.min(base), number.max.max(base));
                assert!(
                    (low..=high).contains(&value),
                    "{key} = {value} at {time_s} s leaves [{low}, {high}]"
                );
            }
        }
    }
}

/// The excursions of the knobs `keys` of `preset`, sampled every `step_s` for `steps` steps.
fn excursions(preset: &Preset, keys: &[&str], step_s: f64, steps: u32) -> Vec<Vec<f64>> {
    let camera = camera();
    let ranges = Ranges::new(&camera);
    let before = fields(preset, &ranges);
    let mut hands = Hands::new(&camera, preset);
    let mut series = vec![Vec::new(); keys.len()];
    for step in 0..steps {
        let after = fields(&hands.at(f64::from(step) * step_s), &ranges);
        for (key, samples) in keys.iter().zip(&mut series) {
            let number = ranges.get(key).unwrap().number().unwrap();
            let base = before[*key][0].as_float().unwrap();
            let value = after[*key][0].as_float().unwrap();
            samples.push(excursion(number, base, value));
        }
    }
    series
}

/// A knob of each scale: linear, logarithmic and the transfer efficiency's loss.
const SCALES: [&str; 3] = [
    "bend.afe.gain_mod.depth",
    "bend.rail.load_ma",
    "bend.clocks.cte",
];

#[test]
fn tracks_move_smoothly_from_frame_to_frame() {
    let (wander_frac, speed_hz, fps) = (0.2, 1.5, 30.0);
    let preset = with_drift(&full_preset(), wander_frac, speed_hz, 0.0);
    let series = excursions(&preset, &SCALES, 1.0 / fps, 1800);
    // In track periods per frame, the track's slope is at most a few points' worth and
    // its slope changes by a bounded amount: a first derivative without jumps.
    let step = speed_hz / fps;
    for (key, samples) in SCALES.iter().zip(&series) {
        let track: Vec<f64> = samples
            .iter()
            .map(|excursion| excursion / wander_frac)
            .collect();
        let largest = track.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        assert!(
            largest <= 1.0 + 1e-9 && largest > 0.4,
            "{key}: the track spans up to {largest}"
        );
        for pair in track.windows(2) {
            let slope = (pair[1] - pair[0]).abs() / step;
            assert!(
                slope < 4.0,
                "{key}: a jump of {slope} track units per period"
            );
        }
        for triple in track.windows(3) {
            let bend = (triple[2] - 2.0 * triple[1] + triple[0]).abs() / (step * step);
            assert!(bend < 12.0, "{key}: a kink of {bend} per period squared");
        }
    }
}

#[test]
fn tracks_are_zero_mean_and_independent_between_knobs() {
    let preset = with_drift(&full_preset(), 0.1, 1.0, 0.0);
    // 3000 track periods, two samples a period.
    let series = excursions(&preset, &SCALES, 0.5, 6000);
    let mean = |samples: &[f64]| samples.iter().sum::<f64>() / samples.len() as f64;
    let deviation = |samples: &[f64]| {
        let m = mean(samples);
        (samples.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / samples.len() as f64).sqrt()
    };
    for (key, samples) in SCALES.iter().zip(&series) {
        let (m, d) = (mean(samples), deviation(samples));
        assert!(d > 0.02, "{key} moves: {d}");
        assert!(
            m.abs() < 0.1 * d,
            "{key} wanders around the preset: mean {m}, deviation {d}"
        );
    }
    for a in 0..SCALES.len() {
        for b in a + 1..SCALES.len() {
            let (ma, mb) = (mean(&series[a]), mean(&series[b]));
            let covariance = series[a]
                .iter()
                .zip(&series[b])
                .map(|(x, y)| (x - ma) * (y - mb))
                .sum::<f64>()
                / series[a].len() as f64;
            let correlation = covariance / (deviation(&series[a]) * deviation(&series[b]));
            assert!(
                correlation.abs() < 0.1,
                "{} and {}: correlation {correlation}",
                SCALES[a],
                SCALES[b]
            );
        }
    }
}

#[test]
fn the_same_seed_and_time_give_the_same_hands_and_another_seed_others() {
    let camera = camera();
    let preset = with_drift(&full_preset(), 0.3, 1.0, 0.5);
    let mut other = preset.clone();
    other.seed += 1;
    let (mut a, mut b, mut c) = (
        Hands::new(&camera, &preset),
        Hands::new(&camera, &preset),
        Hands::new(&camera, &other),
    );
    for time_s in [0.5, 3.0, 40.0] {
        let held = a.at(time_s);
        assert_eq!(held, b.at(time_s));
        let mut theirs = c.at(time_s);
        theirs.seed = preset.seed;
        assert_ne!(held, theirs, "another seed, other tracks");
    }
}

#[test]
fn the_hands_follow_the_clock_not_the_frame_rate() {
    let camera = camera();
    let preset = with_drift(&full_preset(), 0.3, 2.0, 1.0);
    let mut slow = Hands::new(&camera, &preset);
    let mut fast = Hands::new(&camera, &preset);
    for index in 0..150_u32 {
        let at_15 = slow.at(f64::from(index) / 15.0);
        let at_30 = fast.at(f64::from(2 * index) / 30.0);
        assert_eq!(
            at_15,
            at_30,
            "frame {index} at 15 fps, {} at 30 fps",
            2 * index
        );
        let _ = fast.at(f64::from(2 * index + 1) / 30.0);
    }
}

#[test]
fn a_scrub_or_a_restart_finds_the_knobs_where_play_leaves_them() {
    let camera = camera();
    let preset = with_drift(&full_preset(), 0.3, 1.0, 1.5);
    let fps = 24.0;
    let mut play = Hands::new(&camera, &preset);
    let played: Vec<Preset> = (0..400)
        .map(|index| play.at(f64::from(index) / fps))
        .collect();
    let mut scrub = Hands::new(&camera, &preset);
    for index in [399, 12, 250, 251, 3, 399, 0, 180] {
        assert_eq!(
            scrub.at(f64::from(index) / fps),
            played[index as usize],
            "frame {index}"
        );
    }

    // The simulator: playing through and restarting at a frame hold the same preset.
    let scene = scene();
    let mut through = build(&camera, &preset);
    for index in 0..120_u32 {
        through.drift_to(f64::from(index) / fps).unwrap();
        through.frame(&scene, u64::from(index));
    }
    let mut restart = build(&camera, &preset);
    restart.drift_to(119.0 / fps).unwrap();
    assert_eq!(restart.held(), through.held());
    assert_eq!(restart.preset(), &preset, "the preset as set stays");
    assert_ne!(restart.held(), &preset);
    restart.reset();
    restart.drift_to(0.0).unwrap();
    assert_eq!(
        restart.held(),
        &preset,
        "back at the start, the preset itself"
    );
}

/// The settings a jog can move, as text: bus switches, waveforms, probes.
fn settings(preset: &Preset) -> Vec<String> {
    let mut settings = Vec::new();
    if let Some(bus) = &preset.bend.bus {
        let mut pins = bus.source_pins.clone();
        pins.sort_unstable();
        settings.extend([
            format!("{pins:?}"),
            bus.target.to_string(),
            format!("{:?}", bus.function),
            format!("{:?}", bus.pot_node),
            bus.common_bus.to_string(),
        ]);
    }
    if let Some(afe) = &preset.bend.afe {
        settings.push(format!("{:?}", afe.inject.as_ref().map(|i| i.wave)));
        settings.push(format!("{:?}", afe.gain_mod.as_ref().map(|g| g.wave)));
    }
    // A probe's pin, and its rail or, for a bridge, its other pin; a bridge stays a bridge.
    let probe = |pin: u8, kind: FaultKind, with: Option<u8>| {
        let other = with.map_or_else(|| kind.to_string(), |with| format!("with {with}"));
        [pin.to_string(), other]
    };
    if let Some(memory) = &preset.bend.memory {
        for fault in &memory.faults {
            settings.extend(probe(fault.pin, fault.kind, fault.with));
        }
        for fault in &memory.data_faults {
            settings.extend(probe(fault.pin, fault.kind, fault.with));
        }
    }
    settings
}

#[test]
fn jogs_move_one_setting_at_a_time_and_keep_the_preset_valid() {
    let camera = camera();
    let ranges = Ranges::new(&camera);
    let base = with_drift(&full_preset(), 0.0, 1.0, 2.0);
    let fixed = |preset: &Preset| {
        let fields = fields(preset, &ranges);
        fields
            .into_iter()
            .filter(|(key, _)| {
                ranges
                    .get(key)
                    .is_none_or(|range| range.motion() != Motion::Jog)
            })
            .collect::<BTreeMap<_, _>>()
    };
    let still = fixed(&base);
    let mut hands = Hands::new(&camera, &base);
    let mut sim = build(&camera, &base);
    let mut last = settings(&base);
    let mut moved = vec![0_u32; last.len()];
    let (step_s, steps) = (0.01, 12_000);
    for step in 1..=steps {
        let time_s = f64::from(step) * step_s;
        let held = hands.at(time_s);
        let now = settings(&held);
        assert_eq!(now.len(), last.len());
        let changed: Vec<usize> = (0..now.len()).filter(|&i| now[i] != last[i]).collect();
        assert!(
            changed.len() <= 1,
            "at {time_s} s a jog moved {changed:?}: {last:?} to {now:?}"
        );
        for &index in &changed {
            moved[index] += 1;
        }
        if !changed.is_empty() {
            held.validate()
                .unwrap_or_else(|error| panic!("at {time_s} s: {error}"));
            sim.set_preset(held.clone())
                .unwrap_or_else(|error| panic!("at {time_s} s: {error}"));
            assert_eq!(
                fixed(&held),
                still,
                "at {time_s} s only a jog's setting moves"
            );
        }
        last = now;
    }
    // 120 s at 2 Hz: about 240 jogs, spread over every setting.
    let total: u32 = moved.iter().sum();
    assert!(
        (180..=300).contains(&total),
        "{total} jogs in 120 s at 2 Hz"
    );
    assert!(
        moved.iter().all(|&count| count > 0),
        "every setting moved: {moved:?}"
    );
    let bus = hands.at(120.0).bend.bus.unwrap();
    assert!(!bus.source_pins.is_empty(), "the bank keeps a source");
}

#[test]
fn drift_to_keeps_the_running_camera_and_leaves_the_preset_as_set() {
    let camera = camera();
    let preset = with_drift(&shipped("a520-hpf"), 0.3, 2.0, 0.0);
    let scene = scene();
    let mut sim = build(&camera, &preset);
    assert_eq!(sim.drift_to(0.0).unwrap(), KEPT, "time 0 changes nothing");
    assert_eq!(sim.held(), &preset);
    for index in 1..10_u32 {
        let outcome = sim.drift_to(f64::from(index) / 10.0).unwrap();
        assert_eq!(outcome, KEPT, "a turned pot keeps the bend's charge");
        sim.frame(&scene, u64::from(index));
    }
    assert_eq!(sim.preset(), &preset);
    let pot = sim.held().bend.bus.as_ref().unwrap().pot_kohm;
    assert_ne!(
        pot,
        preset.bend.bus.as_ref().unwrap().pot_kohm,
        "the pot has turned"
    );

    // Without hands, drift_to does nothing at all.
    let plain = shipped("a520-hpf");
    let mut still = build(&camera, &plain);
    assert_eq!(still.drift_to(5.0).unwrap(), KEPT);
    assert_eq!(still.held(), &plain);

    // A new preset replaces the hands, and its knobs start where it puts them.
    let calmer = with_drift(&shipped("a520-hpf"), 0.05, 0.5, 0.0);
    sim.set_preset(calmer.clone()).unwrap();
    assert_eq!(sim.held(), &calmer);
    sim.drift_to(3.0).unwrap();
    let mut hands = Hands::new(&camera, &calmer);
    assert_eq!(sim.held(), &hands.at(3.0));
}

/// Pins the bytes of a few drifted presets, so a platform that rounds differently fails.
///
/// The tracks hash with the crate's own noise and take their logarithms and
/// exponentials from `vcb_core::math`, so the values are the same everywhere. After an
/// intended change of the tracks, the jogs or the range table, print the new hash with
/// `cargo test -p vcb_core --test drift -- --nocapture` and update it.
#[test]
fn drifted_presets_have_the_same_bytes_on_every_platform() {
    let camera = camera();
    let mut hands = Hands::new(&camera, &with_drift(&full_preset(), 0.4, 1.3, 0.8));
    let text: String = [0.7, 3.1, 12.9, 47.0]
        .into_iter()
        .map(|time_s| toml::to_string(&hands.at(time_s)).unwrap())
        .collect();
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    println!("drift hash: {hash:#018x}");
    assert_eq!(
        hash, PINNED_DRIFT,
        "the drifted presets changed; see this test's documentation"
    );
}

/// The FNV-1a hash of the TOML of the full preset drifted to four times.
const PINNED_DRIFT: u64 = 0xd673_7409_9593_ede3;
