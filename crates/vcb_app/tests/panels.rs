//! The scene, sensor, clock, AFE and processor panels write presets that survive TOML,
//! keep only what the user touched, and with the bus panel, the four panels of
//! milestone 3, the sensor and reset blocks and the light leak and serial link blocks
//! reproduce every shipped preset; the strip leads to every bend's panel.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use eframe::egui::{self, RawInput, Shape};
use vcb_app::panels::afe::{self, AfePanel, ResetPanel, SerialPanel};
use vcb_app::panels::clocks::{self, ClocksPanel};
use vcb_app::panels::isp::{self, Field};
use vcb_app::panels::memory::MemoryPanel;
use vcb_app::panels::optics::OpticsPanel;
use vcb_app::panels::rail::RailPanel;
use vcb_app::panels::readout::{self, ReadoutPanel};
use vcb_app::panels::reclock::ReclockPanel;
use vcb_app::panels::sensor::{LeakPanel, SensorBendPanel};
use vcb_app::panels::strip::Stage;
use vcb_app::panels::{Bench, PanelId, Panels, Scale, sensor};
use vcb_app::presets;
use vcb_core::afe::{GainMod, Inject, Wave};
use vcb_core::codec::Quality;
use vcb_core::isp::{AeMode, WbMode};
use vcb_core::preset::{
    ClockBend, Edge, FaultKind, IspOverride, LeakBend, MemoryBend, Mode, OpticsBend, RailBend,
    ReclockBend, ResetBend, Resolution, SensorBend, SerialBend,
};
use vcb_core::random::{Band, Ranges};
use vcb_core::{Camera, Preset, Timing};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn camera() -> Camera {
    presets::load_camera(&root().join("cameras"), "a520").expect("the A520 camera file")
}

/// Every shipped preset by name.
fn shipped() -> Vec<(String, Preset)> {
    let entries = presets::discover(&root().join("presets")).expect("the presets folder");
    assert!(
        entries.len() >= 4,
        "the shipped presets are found: {entries:?}"
    );
    entries
        .into_iter()
        .map(|entry| {
            let text = fs::read_to_string(&entry.path).expect("readable");
            let preset = presets::from_toml(&text).expect("the shipped preset is valid");
            (entry.name, preset)
        })
        .collect()
}

/// Writes `preset` as TOML and reads it back, checking that nothing changed.
fn through_toml(preset: &Preset) -> Preset {
    let text = presets::to_toml(preset).expect("the preset serialises");
    let parsed = presets::from_toml(&text).expect("the written preset parses and validates");
    assert_eq!(&parsed, preset, "the preset survives TOML:\n{text}");
    parsed
}

/// Switches on the controls of stage 19: data pins and heat on the memory, a light leak
/// and a noisy serial link.
fn stage19(panels: &mut Panels) {
    let data = &mut panels.memory.data;
    assert!(data.set_kind(5, Some(FaultKind::High), 16));
    assert!(data.set_kind(8, Some(FaultKind::Bridge), 16));
    assert!(data.set_marginal(8, true));
    panels.memory.temperature_c = Some(100.0);
    panels.leak = LeakPanel {
        enabled: true,
        bend: LeakBend {
            edge: Edge::Bottom,
            radiance: 0.8,
            spread_frac: 0.2,
            colour: [1.0, 0.5, 0.3],
            nir: 1.5,
        },
    };
    panels.serial = SerialPanel {
        enabled: true,
        bend: SerialBend { bit_error: 0.002 },
    };
}

/// A heated, biased and damaged sensor.
fn bent_sensor() -> SensorBendPanel {
    SensorBendPanel {
        enabled: true,
        damaged: true,
        bend: SensorBend {
            temperature_c: Some(48.0),
            substrate_v: Some(11.2),
            dead_columns_per_mpix: 0.8,
            hot_columns_per_mpix: 0.3,
            trap_columns_per_mpix: 2.5,
            trap_capacity_e: Some(1500.0),
            dead_clusters_per_mpix: 1.5,
            hot_clusters_per_mpix: 6.0,
        },
    }
}

/// A preset that uses every panel.
fn everything() -> (Preset, Panels) {
    let mut preset = presets::load_preset(&root().join("presets/a520-div.toml")).expect("shipped");
    preset.scene.headroom = 4.0;
    preset.scene.shoulder_start = 0.65;
    let mut panels = Panels::from_preset(&preset);
    panels.clocks = ClocksPanel {
        enabled: true,
        bend: ClockBend {
            cte: Some(0.9993),
            v_pulse_drop_hz: 3.5,
            v_stall_lines: 12.0,
            h_glitch_hz: 0.4,
            h_shift_frac: 0.35,
        },
    };
    panels.afe = AfePanel {
        enabled: true,
        inject_on: true,
        inject: Inject {
            wave: Wave::Saw,
            freq_hz: 4400.0,
            amplitude_v: 0.03,
            phase_skew: 0.125,
        },
        gain_on: true,
        gain_mod: GainMod {
            wave: Wave::Noise,
            freq_hz: 25.0,
            depth: 0.3,
            phase_skew: -0.0625,
        },
        cds_lag_px: 2.5,
        cds_mix: 0.4,
    };
    panels.optics = OpticsPanel {
        enabled: true,
        lens: true,
        bend: OpticsBend {
            ir_cut_pulled_frac: 0.6,
            nir_weights: [0.5, 0.4, 0.1],
            foliage_nir: 3.0,
            nir_scale: 1.2,
            lateral_ca_frac: Some([0.005, -0.002]),
            decentre_frac: [-0.25, 0.4],
        },
    };
    panels.reclock = ReclockPanel {
        enabled: true,
        bend: ReclockBend {
            drift_ppm: 200.0,
            hd_lock_px: 8.0,
            ..ReclockBend::new(26.99)
        },
    };
    panels.memory.enabled = true;
    assert!(panels.memory.address.set_kind(3, Some(FaultKind::Low), 12));
    assert!(
        panels
            .memory
            .address
            .set_kind(7, Some(FaultKind::Bridge), 12)
    );
    assert!(panels.memory.address.set_marginal(7, true));
    stage19(&mut panels);
    panels.rail = RailPanel {
        enabled: true,
        bend: RailBend {
            load_ma: 120.0,
            ripple_mv: 15.0,
            source_ohm: Some(0.8),
            ..RailBend::default()
        },
    };
    panels.sensor = bent_sensor();
    panels.reset = ResetPanel {
        enabled: true,
        bend: ResetBend {
            drop_hz: 150.0,
            hold_px: 24.0,
            reset_frac: 0.6,
        },
    };
    panels.apply(&mut preset);
    isp::set(&mut preset.isp, Field::ToneContrast, 1.4);
    isp::set(&mut preset.isp, Field::SharpenRadius, 0.001);
    isp::set_wb(&mut preset.isp, Some(WbMode::Servo));
    isp::set_ae(&mut preset.isp, Some(AeMode::Scene));
    isp::set_phase(&mut preset.isp, Some([1, 0]));
    preset.readout.jpeg = Some(Quality::Fine);
    sensor::set_exposure(&mut preset.sensor, Some(0.004));
    (preset, panels)
}

#[test]
fn every_shipped_preset_survives_the_panels() {
    for (name, preset) in shipped() {
        let mut rebuilt = preset.clone();
        Panels::from_preset(&preset).apply(&mut rebuilt);
        assert_eq!(rebuilt, preset, "{name} survives the bend panels");

        let mut clocks = preset.clone();
        ClocksPanel::from_preset(&preset).apply(&mut clocks);
        assert_eq!(clocks, preset, "{name} survives the clock panel");
        let mut afe_only = preset.clone();
        AfePanel::from_preset(&preset).apply(&mut afe_only);
        assert_eq!(afe_only, preset, "{name} survives the AFE panel");
        let mut alone = preset.clone();
        OpticsPanel::from_preset(&preset).apply(&mut alone);
        ReclockPanel::from_preset(&preset).apply(&mut alone);
        MemoryPanel::from_preset(&preset).apply(&mut alone);
        RailPanel::from_preset(&preset).apply(&mut alone);
        SensorBendPanel::from_preset(&preset).apply(&mut alone);
        ResetPanel::from_preset(&preset).apply(&mut alone);
        LeakPanel::from_preset(&preset).apply(&mut alone);
        SerialPanel::from_preset(&preset).apply(&mut alone);
        ReadoutPanel::from_preset(&preset).apply(&mut alone);
        assert_eq!(
            alone, preset,
            "{name} survives the optics, master clock, memory and power panels, the sensor, reset, leak and serial blocks and the long edge"
        );
        through_toml(&rebuilt);
    }
}

#[test]
fn a_preset_using_every_panel_round_trips_through_toml() {
    let (preset, panels) = everything();
    let parsed = through_toml(&preset);
    assert_eq!(
        Panels::from_preset(&parsed),
        panels,
        "the panels read back their own preset"
    );
    let mut rebuilt = parsed.clone();
    Panels::from_preset(&parsed).apply(&mut rebuilt);
    assert_eq!(rebuilt, preset);
    assert!(parsed.bend.clocks.is_some() && parsed.bend.afe.is_some());
    assert!(
        parsed.bend.bus.is_some(),
        "the shipped bus bend stays patched in"
    );
    let bend = &parsed.bend;
    assert!(bend.optics.is_some() && bend.clock.is_some() && bend.rail.is_some());
    assert!(bend.sensor.is_some() && bend.reset.is_some());
    assert!(bend.leak.is_some() && bend.serial.is_some());
    let memory = bend.memory.as_ref().expect("the memory bend");
    assert_eq!(
        memory
            .faults
            .iter()
            .map(|fault| fault.pin)
            .collect::<Vec<_>>(),
        [10, 3, 7],
        "the default a10 first, then the pins in the order they were set"
    );
    assert_eq!(
        memory
            .data_faults
            .iter()
            .map(|fault| fault.pin)
            .collect::<Vec<_>>(),
        [5, 8],
        "the data pins in the order they were set"
    );
    assert_eq!(memory.temperature_c, Some(100.0));
}

#[test]
fn a_switched_off_bend_leaves_the_preset_but_keeps_its_values() {
    let (preset, mut panels) = everything();
    panels.clocks.enabled = false;
    panels.afe.enabled = false;
    panels.optics.enabled = false;
    panels.optics.lens = false;
    panels.reclock.enabled = false;
    panels.memory.enabled = false;
    panels.rail.enabled = false;
    panels.sensor.enabled = false;
    panels.sensor.damaged = false;
    panels.reset.enabled = false;
    panels.leak.enabled = false;
    panels.serial.enabled = false;
    let mut off = preset.clone();
    panels.apply(&mut off);
    assert!(off.bend.clocks.is_none() && off.bend.afe.is_none());
    let bend = &off.bend;
    assert!(
        bend.optics.is_none()
            && bend.clock.is_none()
            && bend.memory.is_none()
            && bend.rail.is_none()
            && bend.sensor.is_none()
            && bend.reset.is_none()
            && bend.leak.is_none()
            && bend.serial.is_none(),
        "a switched-off bend writes no section"
    );
    through_toml(&off);

    let mut reloaded = panels.clone();
    reloaded.load(&off);
    assert!(!reloaded.clocks.enabled && !reloaded.afe.enabled);
    assert_eq!(
        reloaded.clocks.bend, panels.clocks.bend,
        "the clock values wait for the bend to be switched on again"
    );
    assert_eq!(reloaded.afe.inject, panels.afe.inject);
    assert_eq!(
        reloaded, panels,
        "every panel keeps its values through a preset without its bend"
    );

    reloaded.clocks.enabled = true;
    reloaded.afe.enabled = true;
    reloaded.optics.enabled = true;
    reloaded.optics.lens = true;
    reloaded.reclock.enabled = true;
    reloaded.memory.enabled = true;
    reloaded.rail.enabled = true;
    reloaded.sensor.enabled = true;
    reloaded.sensor.damaged = true;
    reloaded.reset.enabled = true;
    reloaded.leak.enabled = true;
    reloaded.serial.enabled = true;
    let mut on = off.clone();
    reloaded.apply(&mut on);
    assert_eq!(
        on, preset,
        "switching the bends on again restores the same sections"
    );
}

#[test]
fn the_afe_parts_switch_on_and_off_on_their_own() {
    let mut panel = AfePanel {
        enabled: true,
        inject_on: false,
        gain_on: true,
        ..AfePanel::default()
    };
    let bend = panel.bend().expect("the bend is on");
    assert!(
        bend.inject.is_none(),
        "a disconnected oscillator is not written"
    );
    assert!(bend.gain_mod.is_some());
    let mut preset = Preset::new("a520");
    panel.apply(&mut preset);
    let parsed = through_toml(&preset);

    panel.inject.freq_hz = 50.0;
    panel.load(&parsed);
    assert!(!panel.inject_on);
    assert!(
        (panel.inject.freq_hz - 50.0).abs() < f64::EPSILON,
        "loading a preset without injection keeps the oscillator's dial"
    );

    let plain = AfePanel {
        enabled: true,
        inject_on: false,
        gain_on: false,
        ..AfePanel::default()
    };
    let mut preset = Preset::new("a520");
    plain.apply(&mut preset);
    assert_eq!(
        AfePanel::from_preset(&through_toml(&preset)).bend(),
        plain.bend(),
        "an AFE bend with only the CDS settings round-trips"
    );
}

/// The text the AFE panel paints, drawn once on a context without a renderer.
fn afe_panel_text(panel: &mut AfePanel) -> Vec<String> {
    fn collect(shape: &Shape, out: &mut Vec<String>) {
        match shape {
            Shape::Text(text) => out.push(text.galley.text().to_owned()),
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, out)),
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    let ranges = Ranges::new(&camera());
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        let mut bench = Bench::new(&ranges, Band::Broken, None);
        panel.show(ui, &mut bench, None);
    });
    // No renderer takes the font atlas.
    output.textures_delta.clear();
    let mut text = Vec::new();
    for clipped in &output.shapes {
        collect(&clipped.shape, &mut text);
    }
    text
}

#[test]
fn the_gain_modulation_has_its_own_phase_skew_beside_the_injection_s() {
    let mut panel = AfePanel {
        enabled: true,
        gain_on: true,
        ..AfePanel::default()
    };
    assert!(
        panel.gain_mod.phase_skew.abs() < f64::EPSILON,
        "a fresh gain modulation is level"
    );
    let skews = afe_panel_text(&mut panel)
        .iter()
        .filter(|text| text.as_str() == "Phase skew")
        .count();
    assert_eq!(skews, 2, "one phase skew knob for each oscillator");

    // One carrier on both paths: the gain's skew survives TOML apart from the injection's.
    panel.inject.phase_skew = 0.01;
    panel.gain_mod.phase_skew = 0.01;
    panel.gain_mod.freq_hz = panel.inject.freq_hz;
    let mut preset = Preset::new("a520");
    panel.apply(&mut preset);
    let loaded = AfePanel::from_preset(&through_toml(&preset));
    assert_eq!(loaded.bend(), panel.bend());
    panel.gain_mod.phase_skew = -0.2;
    panel.apply(&mut preset);
    let gain_mod = through_toml(&preset).bend.afe.and_then(|afe| afe.gain_mod);
    assert!(
        gain_mod.is_some_and(|gain_mod| (gain_mod.phase_skew + 0.2).abs() < 1e-12),
        "the gain's skew is written on its own"
    );
    let skew = afe::GAIN_SKEW.knob(&Ranges::new(&camera()));
    assert!(skew.range.contains(&-0.2) && skew.range.contains(&0.01));
}

#[test]
fn the_transfer_loss_shows_in_ppm_and_is_stored_as_cte() {
    let loss = Scale::LossPpm;
    assert!(
        (loss.show(0.99999) - 10.0).abs() < 1e-6,
        "the A520 loses 10 ppm"
    );
    assert!((loss.store(1000.0) - 0.999).abs() < 1e-12);
    assert!((loss.store(loss.show(0.9995)) - 0.9995).abs() < 1e-12);
    let trail = clocks::trail_lines(0.999, 1704);
    assert!(
        (trail - 1.7).abs() < 0.01,
        "1000 ppm over 1704 transfers trails about 1.7 lines, got {trail}"
    );
    let percent = Scale::Times(100.0);
    assert!((percent.store(percent.show(0.35)) - 0.35).abs() < 1e-12);
}

#[test]
fn the_oscillator_frequency_shows_its_length_in_lines() {
    let camera = camera();
    let timing = Timing::derive(&camera, &Preset::new("a520"), 2272, 1704).expect("native still");
    let lines = timing.lines_per_cycle(1000.0);
    assert!(
        (7.0..8.5).contains(&lines),
        "1 kHz at a 132 µs line spans about 7.6 lines, got {lines}"
    );
    let shown = afe::cycle_length(1000.0, &timing);
    assert!(shown.ends_with("lines per cycle"), "{shown}");
    assert!(shown.starts_with("7."), "{shown}");
    let fast = afe::cycle_length(1e6, &timing);
    assert!(
        fast.ends_with("px per cycle"),
        "below a line the length is in pixels: {fast}"
    );
}

#[test]
fn processor_overrides_hold_only_what_was_touched() {
    let camera = camera();
    let mut preset = Preset::new("a520");
    assert_eq!(
        isp::value(preset.isp.as_ref(), &camera, Field::ToneContrast),
        (camera.isp.tone_contrast, false),
        "an untouched setting shows the camera's value"
    );
    isp::set(&mut preset.isp, Field::ToneContrast, 1.5);
    assert_eq!(
        preset.isp,
        Some(IspOverride {
            tone_contrast: Some(1.5),
            ..IspOverride::default()
        })
    );
    assert_eq!(
        isp::value(preset.isp.as_ref(), &camera, Field::ToneContrast),
        (1.5, true)
    );
    for field in Field::ALL {
        if field != Field::ToneContrast {
            assert_eq!(
                isp::value(preset.isp.as_ref(), &camera, field),
                (field.camera(&camera), false),
                "{field:?} stays the camera's"
            );
        }
    }
    let text = presets::to_toml(&preset).expect("serialises");
    assert!(text.contains("tone_contrast"), "{text}");
    assert!(
        !text.contains("tone_toe"),
        "untouched values are not written:\n{text}"
    );
    through_toml(&preset);

    isp::reset(&mut preset.isp, Field::ToneContrast);
    assert!(
        preset.isp.is_none(),
        "resetting the last override removes [isp]"
    );

    isp::set_wb(&mut preset.isp, Some(WbMode::Auto));
    isp::set_ae(&mut preset.isp, Some(AeMode::Servo));
    through_toml(&preset);
    isp::set_wb(&mut preset.isp, None);
    assert!(preset.isp.is_some(), "the auto-exposure override remains");
    isp::set_ae(&mut preset.isp, None);
    assert!(preset.isp.is_none());
}

#[test]
fn a_hand_written_colour_matrix_survives_the_processor_panel() {
    let camera = camera();
    let mut preset = Preset::new("a520");
    preset.isp = Some(IspOverride {
        xyz_to_cam: Some(camera.isp.xyz_to_cam),
        ..IspOverride::default()
    });
    isp::set(&mut preset.isp, Field::SharpenGain, 0.8);
    isp::reset(&mut preset.isp, Field::SharpenGain);
    assert_eq!(
        preset.isp.as_ref().and_then(|isp| isp.xyz_to_cam),
        Some(camera.isp.xyz_to_cam),
        "values the panel does not show are kept"
    );
    through_toml(&preset);
}

#[test]
fn every_processor_knob_spans_its_camera_value() {
    let camera = camera();
    let width = f64::from(camera.sensor.native_width);
    let ranges = Ranges::new(&camera);
    for field in Field::ALL {
        let knob = field.dial_at(width).knob(&ranges);
        let shown = knob.scale.show(field.camera(&camera));
        assert!(
            knob.range.contains(&shown),
            "{field:?}: the camera's {shown} lies outside {:?}",
            knob.range
        );
    }
}

#[test]
fn the_scene_panel_values_survive_toml() {
    let mut preset = Preset::new("a520");
    preset.scene.headroom = 6.5;
    preset.scene.shoulder_start = 0.55;
    through_toml(&preset);
    let shown = Scale::Times(100.0).show(preset.scene.shoulder_start);
    assert!(
        (shown - 55.0).abs() < 1e-9,
        "the shoulder shows in percent of white"
    );
}

#[test]
fn the_exposure_is_a_preset_override_that_survives_toml() {
    let camera = camera();
    let mut preset = Preset::new("a520");
    let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
    assert!(
        close(
            sensor::integration_s(&camera, &preset, Mode::Still),
            camera.still.exposure_s
        ),
        "untouched, the camera's still exposure applies"
    );
    assert!(
        close(
            sensor::integration_s(&camera, &preset, Mode::Movie),
            camera.movie.exposure_s.min(1.0 / camera.movie.fps)
        ),
        "movie mode integrates the camera's movie exposure"
    );

    sensor::set_exposure(&mut preset.sensor, Some(0.25));
    assert_eq!(sensor::exposure_override(&preset), Some(0.25));
    let text = presets::to_toml(&preset).expect("serialises");
    assert!(
        text.contains("exposure_s"),
        "the exposure is saved:\n{text}"
    );
    through_toml(&preset);
    assert!(close(
        sensor::integration_s(&camera, &preset, Mode::Still),
        0.25
    ));
    let movie = sensor::integration_s(&camera, &preset, Mode::Movie);
    assert!(
        (movie - 1.0 / camera.movie.fps).abs() < 1e-12,
        "the electronic shutter integrates at most one frame, got {movie}"
    );

    sensor::set_exposure(&mut preset.sensor, None);
    assert!(
        preset.sensor.is_none(),
        "resetting the exposure removes [sensor]"
    );
    let knob = sensor::EXPOSURE.knob(&Ranges::new(&camera));
    for exposure_s in [camera.still.exposure_s, camera.movie.exposure_s] {
        assert!(knob.range.contains(&knob.scale.show(exposure_s)));
    }
}

#[test]
fn a_longer_exposure_brightens_the_running_camera_without_a_rebuild() {
    let mut preset = Preset::new("a520");
    preset.readout.resolution = Resolution::MatchInput;
    let scene = vcb_core::Scene::from_srgb8(64, 48, &[60; 64 * 48 * 3]);
    let mut simulator = vcb_core::Simulator::builder((camera(), preset.clone()))
        .input_size(64, 48)
        .build()
        .expect("builds");
    let mean = |frame: &vcb_core::Frame| {
        frame
            .rgb()
            .iter()
            .map(|&value| f64::from(value))
            .sum::<f64>()
            / frame.rgb().len() as f64
    };
    let short = mean(simulator.frame(&scene, 0));
    sensor::set_exposure(&mut preset.sensor, Some(0.032));
    let reconfigured = simulator.set_preset(preset).expect("valid");
    assert!(reconfigured.state_kept(), "{reconfigured}");
    let long = mean(simulator.frame(&scene, 1));
    assert!(
        long > short + 20.0,
        "two stops more light brighten a mid-dark frame: {short:.1} -> {long:.1}"
    );
}

#[test]
fn the_strip_follows_the_signal_and_marks_the_bends() {
    let names: Vec<&str> = Stage::ALL.iter().map(|stage| stage.name()).collect();
    assert_eq!(
        names,
        [
            "Scene",
            "Sensor",
            "Readout",
            "AFE",
            "ADC",
            "Bus",
            "Clock",
            "Processor",
            "Memory",
            "JPEG"
        ]
    );
    let clean = Preset::new("a520");
    assert_eq!(
        Stage::Adc.panel(&clean),
        PanelId::Bus,
        "the ADC leads to the bus on its lines"
    );
    assert_eq!(Stage::Clock.panel(&clean), PanelId::Clock);
    assert_eq!(Stage::Memory.panel(&clean), PanelId::Memory);
    assert_eq!(Stage::Jpeg.panel(&clean), PanelId::Jpeg);
    for stage in Stage::ALL {
        assert_eq!(
            stage.panel(&clean),
            stage.home(),
            "{stage:?} leads to its own panel while nothing bends it"
        );
    }

    assert!(Stage::ALL.iter().all(|stage| !stage.is_bent(&clean)));
    let (bent, _) = everything();
    let marked: Vec<Stage> = Stage::ALL
        .into_iter()
        .filter(|stage| stage.is_bent(&bent))
        .collect();
    assert_eq!(
        marked,
        [
            Stage::Scene,
            Stage::Sensor,
            Stage::Readout,
            Stage::Afe,
            Stage::Bus,
            Stage::Clock,
            Stage::Processor,
            Stage::Memory,
            Stage::Jpeg
        ]
    );

    let bent_by = |bend: fn(&mut Preset)| {
        let mut preset = Preset::new("a520");
        bend(&mut preset);
        Stage::ALL
            .into_iter()
            .filter(|stage| stage.is_bent(&preset))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        bent_by(|p| p.bend.clock = Some(ReclockBend::new(26.4))),
        [Stage::Clock]
    );
    assert_eq!(
        bent_by(|p| p.bend.memory = Some(MemoryBend::default())),
        [Stage::Memory]
    );
    assert_eq!(
        bent_by(|p| p.bend.rail = Some(RailBend::default())),
        [Stage::Afe, Stage::Bus, Stage::Processor],
        "the rail lights the stages it feeds"
    );
    assert_eq!(
        bent_by(|p| p.bend.optics = Some(OpticsBend::default())),
        [Stage::Scene],
        "a pulled IR-cut filter lights the scene"
    );
    assert_eq!(
        bent_by(|p| p.bend.sensor = Some(SensorBend::default())),
        [Stage::Sensor],
        "the sensor bend lights the sensor"
    );
    assert_eq!(
        bent_by(|p| p.bend.reset = Some(ResetBend::default())),
        [Stage::Afe],
        "the reset gate lights the AFE"
    );
}

#[test]
fn every_bend_panel_is_reachable_from_the_strip() {
    let with = |bend: fn(&mut Preset)| {
        let mut preset = Preset::new("a520");
        bend(&mut preset);
        preset
    };
    let optics = with(|p| p.bend.optics = Some(OpticsBend::default()));
    let rail = with(|p| p.bend.rail = Some(RailBend::default()));
    let clock = with(|p| p.bend.clock = Some(ReclockBend::new(26.7)));
    let memory = with(|p| p.bend.memory = Some(MemoryBend::default()));
    let sensor = with(|p| p.bend.sensor = Some(SensorBend::default()));
    let reset = with(|p| p.bend.reset = Some(ResetBend::default()));
    let leak = with(|p| p.bend.leak = Some(LeakBend::default()));
    let serial = with(|p| p.bend.serial = Some(SerialBend::default()));
    assert_eq!(Stage::Scene.panel(&optics), PanelId::Optics);
    assert_eq!(Stage::Clock.panel(&clock), PanelId::Clock);
    assert_eq!(Stage::Memory.panel(&memory), PanelId::Memory);
    assert_eq!(Stage::Sensor.panel(&sensor), PanelId::Sensor);
    assert_eq!(Stage::Afe.panel(&reset), PanelId::Afe);
    assert_eq!(Stage::Sensor.panel(&leak), PanelId::Sensor);
    assert_eq!(Stage::Afe.panel(&serial), PanelId::Afe);
    for stage in [Stage::Afe, Stage::Bus, Stage::Processor] {
        assert_eq!(
            stage.panel(&rail),
            PanelId::Power,
            "{stage:?} lit by the rail alone leads to the Power panel"
        );
        assert!(
            stage.hover(&rail).contains("Power panel"),
            "{}",
            stage.hover(&rail)
        );
    }
    let (everything, _) = everything();
    let mut both = everything.clone();
    both.bend.rail = Some(RailBend::default());
    assert_eq!(
        Stage::Afe.panel(&both),
        PanelId::Afe,
        "a stage's own bend comes before the rail"
    );

    let reachable: HashSet<PanelId> = [
        Preset::new("a520"),
        optics,
        rail,
        clock,
        memory,
        sensor,
        reset,
        leak,
        serial,
        everything,
    ]
    .iter()
    .flat_map(|preset| Stage::ALL.map(|stage| stage.panel(preset)))
    .collect();
    for panel in [
        PanelId::Optics,
        PanelId::Sensor,
        PanelId::Clock,
        PanelId::Memory,
        PanelId::Power,
        PanelId::Clocks,
        PanelId::Afe,
    ] {
        assert!(
            reachable.contains(&panel),
            "{panel:?} is reachable from the strip"
        );
    }
}

#[test]
fn the_long_edge_loads_applies_and_round_trips() {
    let mut preset = Preset::new("a520");
    preset.readout.resolution = Resolution::MatchInput;
    let mut panels = Panels::from_preset(&preset);
    assert_eq!(panels.readout, ReadoutPanel::default(), "no limit: off");
    panels.readout.long_edge_px = 400.0;
    panels.apply(&mut preset);
    assert_eq!(preset.readout.long_edge, Some(400));
    let text = presets::to_toml(&preset).expect("serialises");
    assert!(text.contains("long_edge = 400"), "{text}");
    let parsed = through_toml(&preset);
    assert_eq!(
        Panels::from_preset(&parsed),
        panels,
        "the panels read back their own long edge"
    );

    preset.readout.resolution = Resolution::Native;
    panels.apply(&mut preset);
    assert_eq!(
        preset.readout.long_edge, None,
        "a native preset holds no long edge"
    );
    through_toml(&preset);
    assert!(
        (panels.readout.long_edge_px - 400.0).abs() < f64::EPSILON,
        "the knob keeps its setting at native resolution"
    );
    preset.readout.resolution = Resolution::MatchInput;
    panels.apply(&mut preset);
    assert_eq!(
        preset.readout.long_edge,
        Some(400),
        "and gives it back at match input"
    );

    panels.readout.long_edge_px = 0.0;
    panels.apply(&mut preset);
    assert_eq!(preset.readout.long_edge, None, "off writes no limit");
    assert!(
        !presets::to_toml(&preset)
            .expect("serialises")
            .contains("long_edge")
    );
    let mut reloaded = ReadoutPanel {
        long_edge_px: 900.0,
    };
    reloaded.load(&preset);
    assert_eq!(
        reloaded,
        ReadoutPanel::default(),
        "a preset without one loads off"
    );

    for (typed, stored) in [(10.0, 16), (159.6, 160), (4096.0, 4096)] {
        let panel = ReadoutPanel {
            long_edge_px: typed,
        };
        assert_eq!(
            panel.long_edge(Resolution::MatchInput),
            Some(stored),
            "{typed} px is written as {stored}"
        );
        let mut preset = Preset::new("a520");
        preset.readout.resolution = Resolution::MatchInput;
        panel.apply(&mut preset);
        preset
            .validate()
            .expect("the panel writes a valid long edge");
    }
}

#[test]
fn the_long_edge_knob_reads_off_at_zero_and_spans_the_previews() {
    let knob = readout::LONG_EDGE;
    assert!(knob.log, "a size knob is logarithmic");
    assert_eq!(knob.format(0.0), "off");
    assert_eq!(knob.parse("off"), Some(0.0));
    assert_eq!(knob.format(720.0), "720 px");
    assert_eq!(knob.parse("400 px"), Some(400.0));
    for edge in [
        vcb_app::render::GALLERY_LONG_EDGE,
        vcb_app::render::PREVIEW_LONG_EDGE,
        camera().sensor.native_width,
    ] {
        assert!(
            knob.range.contains(&f64::from(edge)),
            "{edge} px lies on the knob"
        );
    }
    assert!((knob.smallest - 160.0).abs() < f64::EPSILON);
    assert!((knob.range.end() - 4096.0).abs() < f64::EPSILON);

    let mut preset = Preset::new("a520");
    preset.readout.resolution = Resolution::MatchInput;
    preset.readout.long_edge = Some(400);
    let timing = Timing::derive(&camera(), &preset, 4000, 3000).expect("derives");
    assert_eq!(
        readout::sensor_readout(&timing),
        "Sensor 400 × 300 photosites (long edge at most 400 px), 300 rows read; output 400 × 300 px"
    );
}

/// Where a label drawn after the readout panel lands, the camera having run `running` frames.
fn below_readout(running: Option<u64>) -> egui::Rect {
    let camera = camera();
    let mut preset = Preset::new("a520");
    let timing = Timing::derive(&camera, &preset, 640, 480).expect("derives");
    let ctx = egui::Context::default();
    let mut below = egui::Rect::NOTHING;
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        ReadoutPanel::default().show(ui, &mut preset, &camera, Some(&timing), running);
        below = ui.label("below").rect;
    });
    // No renderer takes the font atlas.
    output.textures_delta.clear();
    below
}

/// The panels under the readout keep their place when the first full render arrives.
///
/// The power-on line is there before the camera has run, so the render that starts it
/// counting moves no control under a person's pointer.
#[test]
fn the_readout_panel_keeps_its_height_before_the_camera_has_run() {
    let before = below_readout(None);
    assert!(before.is_positive(), "the label is drawn: {before:?}");
    for running in [1, 250] {
        assert_eq!(
            below_readout(Some(running)),
            before,
            "after {running} frames the panel is as tall as before the first"
        );
    }
}

#[test]
fn panel_presets_render_without_errors() {
    let (mut preset, _) = everything();
    preset.readout.resolution = Resolution::MatchInput;
    let scene = vcb_core::Scene::from_srgb8(96, 72, &vec![120; 96 * 72 * 3]);
    let mut simulator = vcb_core::Simulator::builder((camera(), preset))
        .input_size(96, 72)
        .build()
        .expect("every panel writes values the simulator accepts");
    let frame = simulator.frame(&scene, 0);
    assert_eq!((frame.width(), frame.height()), (96, 72));
}
