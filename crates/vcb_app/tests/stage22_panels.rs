//! The controls of stage 22: the lens block of the optics panel, the damaged array of the
//! sensor panel, the processor's mosaic phase and the readout's JPEG quality write only
//! what was touched, keep a lens or a damaged array apart from the filter and the heat,
//! round-trip the shipped presets byte for byte, light their stages, draw and take
//! clicks in a headless ui pass, and reach the running camera as kept state.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Ui};
use vcb_app::panels::optics::{self, OpticsPanel};
use vcb_app::panels::readout::{self, ReadoutPanel};
use vcb_app::panels::sensor::{self, DefectCount, SensorBendPanel};
use vcb_app::panels::strip::Stage;
use vcb_app::panels::{self as panels_mod, Bench, Dial, Edit, Knob, PanelId, Panels, isp};
use vcb_app::presets;
use vcb_app::render::{Job, Renderer};
use vcb_core::codec::Quality;
use vcb_core::preset::{IspOverride, MemoryBend, Mode, OpticsBend, Resolution, SensorBend};
use vcb_core::random::{Band, Ranges};
use vcb_core::sensor::Cfa;
use vcb_core::{Camera, Frame, Preset, Reconfigured, Scene, Simulator};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn camera() -> Camera {
    presets::load_camera(&root().join("cameras"), "a520").expect("the A520 camera file")
}

/// The knob `dial` makes from the A520's range table.
fn knob_of(dial: &Dial) -> Knob {
    dial.knob(&Ranges::new(&camera()))
}

/// Writes `preset` as TOML and reads it back, checking that nothing changed.
fn through_toml(preset: &Preset) -> Preset {
    let text = presets::to_toml(preset).expect("the preset serialises");
    let parsed = presets::from_toml(&text).expect("the written preset parses and validates");
    assert_eq!(&parsed, preset, "the preset survives TOML:\n{text}");
    parsed
}

/// A preset with `apply` written into it, through TOML.
fn written(apply: impl FnOnce(&mut Preset)) -> Preset {
    let mut preset = Preset::new("a520");
    preset.seed = 5;
    apply(&mut preset);
    through_toml(&preset)
}

/// The shipped preset `name`.
fn shipped(name: &str) -> Preset {
    presets::load_preset(&root().join(format!("presets/{name}.toml"))).expect("shipped")
}

/// A lens reassembled with the filter seated: red out, blue in, the axis off to one side.
fn lens_panel() -> OpticsPanel {
    OpticsPanel {
        enabled: false,
        lens: true,
        bend: OpticsBend {
            lateral_ca_frac: Some([0.0035, -0.0025]),
            decentre_frac: [0.3, -0.1],
            ..OpticsBend::default()
        },
    }
}

/// A damaged array on a stock sensor.
fn damaged_panel() -> SensorBendPanel {
    SensorBendPanel {
        enabled: false,
        damaged: true,
        bend: SensorBend {
            dead_columns_per_mpix: 1.5,
            hot_columns_per_mpix: 0.5,
            trap_columns_per_mpix: 2.0,
            trap_capacity_e: Some(3000.0),
            dead_clusters_per_mpix: 3.0,
            hot_clusters_per_mpix: 4.0,
            ..SensorBendPanel::default().bend
        },
    }
}

/// A gradient scene with a dark band, small enough for a quick render.
fn scene(width: u32, height: u32) -> Scene {
    let rgb: Vec<u8> = (0..width * height)
        .flat_map(|i| {
            let (x, y) = (i % width, i / width);
            let level = if y * 3 > height * 2 {
                12
            } else {
                (40 + x * 200 / width) as u8
            };
            [level, level.saturating_add(20), 255 - level]
        })
        .collect();
    Scene::from_srgb8(width, height, &rgb)
}

/// The first frame of `preset` at match-input resolution on `scene`.
fn render(preset: &Preset, scene: &Scene) -> Frame {
    let mut preset = preset.clone();
    preset.readout.resolution = Resolution::MatchInput;
    let mut simulator = Simulator::builder((camera(), preset))
        .input_size(scene.width(), scene.height())
        .build()
        .expect("the preset builds");
    simulator.frame(scene, 0).clone()
}

#[test]
fn a_lens_with_the_filter_seated_writes_the_filter_in_place() {
    let panel = lens_panel();
    let preset = written(|preset| panel.apply(preset));
    let bend = preset.bend.optics.expect("the lens writes the section");
    assert!(
        bend.ir_cut_pulled_frac.abs() < f64::EPSILON,
        "the seated filter is written in place, against the section's default: {bend:?}"
    );
    assert_eq!(bend.lateral_ca_frac, Some([0.0035, -0.0025]));
    assert_eq!(bend.decentre_frac, [0.3, -0.1]);
    let loaded = OpticsPanel::from_preset(&preset);
    assert!(
        loaded.lens && !loaded.enabled,
        "a lens-only section loads with the lens reassembled and the filter seated"
    );
    assert!(
        (loaded.bend.ir_cut_pulled_frac - 1.0).abs() < f64::EPSILON,
        "the filter's knob keeps its own position while the filter is seated"
    );
    let mut again = preset.clone();
    loaded.apply(&mut again);
    assert_eq!(
        presets::to_toml(&again).expect("serialises"),
        presets::to_toml(&preset).expect("serialises"),
        "a lens-only section round-trips byte for byte"
    );

    // Both: the filter pulled part way and the lens reassembled.
    let both = OpticsPanel {
        enabled: true,
        bend: OpticsBend {
            ir_cut_pulled_frac: 0.4,
            ..lens_panel().bend
        },
        ..lens_panel()
    };
    let preset = written(|preset| both.apply(preset));
    assert_eq!(preset.bend.optics, Some(both.bend));
    assert_eq!(OpticsPanel::from_preset(&preset), both);

    // The lens switched off leaves the filter's section with the camera's lens.
    let filter_only = OpticsPanel {
        lens: false,
        ..both.clone()
    };
    let preset = written(|preset| filter_only.apply(preset));
    let bend = preset.bend.optics.expect("the filter is still pulled");
    assert!(bend.lateral_ca_frac.is_none() && bend.decentre_frac == [0.0, 0.0]);
    let text = presets::to_toml(&preset).expect("serialises");
    assert!(
        !text.contains("lateral_ca_frac"),
        "the camera's lens is not written:\n{text}"
    );
    let mut reloaded = both.clone();
    reloaded.load(&preset);
    assert!(!reloaded.lens);
    assert_eq!(
        reloaded.bend, both.bend,
        "the lens keeps its values while it is the factory's"
    );
    reloaded.lens = true;
    let mut on = preset.clone();
    reloaded.apply(&mut on);
    assert_eq!(
        on.bend.optics,
        Some(both.bend),
        "on again restores the same lens"
    );

    let off = OpticsPanel {
        enabled: false,
        lens: false,
        ..both
    };
    let preset = written(|preset| off.apply(preset));
    assert!(
        preset.bend.optics.is_none(),
        "the filter seated and the factory's lens write no section"
    );
}

#[test]
fn the_lens_knobs_never_pull_the_filter() {
    let scene = scene(96, 72);
    let clean = render(&Preset::new("a520"), &scene);
    // A reassembled lens left at the camera's figure on a centred axis: the section is
    // written, the filter in place, and the frame is the clean camera's.
    let camera_lens = OpticsPanel {
        enabled: false,
        lens: true,
        bend: OpticsBend {
            lateral_ca_frac: None,
            ..OpticsBend::default()
        },
    };
    let mut preset = Preset::new("a520");
    camera_lens.apply(&mut preset);
    assert!(
        preset.bend.optics.is_some(),
        "the lens switch writes the section"
    );
    assert_eq!(
        render(&preset, &scene).rgb(),
        clean.rgb(),
        "a seated filter and the camera's lens render the clean camera's bytes"
    );
    assert!(
        Stage::Scene.is_bent(&preset),
        "the reassembled lens lights the scene"
    );
    assert_eq!(Stage::Scene.panel(&preset), PanelId::Optics);

    // Turning a lens knob moves only the lens.
    let mut panel = camera_lens;
    let own = camera().lens.lateral_ca_frac;
    optics::set_lateral(&mut panel.bend.lateral_ca_frac, own, 0, 0.004);
    let mut bent = Preset::new("a520");
    panel.apply(&mut bent);
    let bend = bent.bend.optics.expect("the section");
    assert!(bend.ir_cut_pulled_frac.abs() < f64::EPSILON);
    assert_eq!(bend.lateral_ca_frac, Some([0.004, own[1]]));
    let fringed = render(&bent, &scene);
    assert_ne!(
        fringed.rgb(),
        clean.rgb(),
        "the red shift changes the frame"
    );
    let means = |frame: &Frame| {
        let n = frame.rgb().len() as f64 / 3.0;
        let channel = |c: usize| {
            frame
                .rgb()
                .iter()
                .skip(c)
                .step_by(3)
                .map(|&v| f64::from(v))
                .sum::<f64>()
                / n
        };
        [channel(0), channel(1), channel(2)]
    };
    let (a, b) = (means(&clean), means(&fringed));
    assert!(
        (a[2] - b[2]).abs() < 1.0 && (a[0] - b[0]).abs() < 2.0,
        "no infrared reaches the sensor: the channel means hold, {a:?} against {b:?}"
    );

    // A channel returned to the camera's figure, the other at it too, leaves no override.
    optics::set_lateral(&mut panel.bend.lateral_ca_frac, own, 0, own[0]);
    assert_eq!(panel.bend.lateral_ca_frac, None);
    optics::set_lateral(&mut panel.bend.lateral_ca_frac, own, 1, -0.002);
    assert_eq!(panel.bend.lateral_ca_frac, Some([own[0], -0.002]));
}

#[test]
fn the_lens_readout_measures_the_fringes_at_the_far_corner() {
    let camera = camera();
    let s = &camera.sensor;
    let half_diagonal =
        vcb_core::math::hypot(f64::from(s.native_width), f64::from(s.native_height)) / 2.0;
    let centred = OpticsBend {
        lateral_ca_frac: Some([0.004, -0.003]),
        ..OpticsBend::default()
    };
    let [red, blue] = optics::corner_shift_px(&camera, &centred);
    assert!(
        (red - 0.004 * half_diagonal).abs() < 1e-9 && (blue + 0.003 * half_diagonal).abs() < 1e-9,
        "a centred lens shifts the corner by the fraction of the half diagonal: {red} {blue}"
    );
    assert_eq!(
        optics::lens_readout(&camera, &centred),
        "At the corners, red 5.7 px out and blue 4.3 px in of green, on the 2272 × 1704 sensor."
    );
    let decentred = OpticsBend {
        decentre_frac: [0.3, 0.0],
        ..centred
    };
    let [far_red, _] = optics::corner_shift_px(&camera, &decentred);
    assert!(
        far_red > red * 1.15,
        "the far corner lies farther from a decentred axis: {far_red} against {red}"
    );
    assert!(
        optics::lens_readout(&camera, &decentred).starts_with("At the far corner, red 6.8 px out"),
        "{}",
        optics::lens_readout(&camera, &decentred)
    );
    assert_eq!(
        optics::lens_readout(&camera, &OpticsBend::default()),
        "Red, green and blue meet: no lateral colour.",
        "the A520's own lens has no lateral colour (PROVISIONAL 0)"
    );

    for (name, knob, value) in [
        (
            "fresh red",
            knob_of(&optics::LATERAL_CA[0]),
            optics::FRESH_LATERAL_CA_FRAC[0],
        ),
        (
            "fresh blue",
            knob_of(&optics::LATERAL_CA[1]),
            optics::FRESH_LATERAL_CA_FRAC[1],
        ),
        (
            "camera red",
            knob_of(&optics::LATERAL_CA[0]),
            camera.lens.lateral_ca_frac[0],
        ),
        ("severe", knob_of(&optics::LATERAL_CA[0]), 0.0015),
        ("decentre x", knob_of(&optics::DECENTRE_X), -1.0),
        ("decentre y", knob_of(&optics::DECENTRE_Y), 1.0),
    ] {
        let shown = knob.scale.show(value);
        assert!(
            knob.range.contains(&shown),
            "{name}: {shown} lies outside {:?}",
            knob.range
        );
    }
    assert_eq!(
        knob_of(&optics::LATERAL_CA[0]).format(optics::LATERAL_CA[0].scale.show(0.004)),
        "0.40 % at corner"
    );
    assert_eq!(
        knob_of(&optics::DECENTRE_X).format(optics::DECENTRE_X.scale.show(0.3)),
        "30 % of half width"
    );
}

#[test]
fn a_damaged_array_writes_its_defects_apart_from_the_heat() {
    let panel = damaged_panel();
    let preset = written(|preset| panel.apply(preset));
    let bend = preset.bend.sensor.expect("the damage writes the section");
    assert!(
        bend.temperature_c.is_none() && bend.substrate_v.is_none(),
        "a stock sensor writes the camera's temperature and bias: {bend:?}"
    );
    assert!(bend.has_defects());
    assert_eq!(SensorBendPanel::from_preset(&preset), panel);
    let mut again = preset.clone();
    SensorBendPanel::from_preset(&preset).apply(&mut again);
    assert_eq!(
        presets::to_toml(&again).expect("serialises"),
        presets::to_toml(&preset).expect("serialises"),
        "a defects-only section round-trips byte for byte"
    );

    // Heat and damage together, then each switched off on its own.
    let both = SensorBendPanel {
        enabled: true,
        ..damaged_panel()
    };
    let preset = written(|preset| both.apply(preset));
    assert_eq!(preset.bend.sensor, Some(both.bend));
    assert_eq!(SensorBendPanel::from_preset(&preset), both);
    let intact = SensorBendPanel {
        damaged: false,
        ..both.clone()
    };
    let preset = written(|preset| intact.apply(preset));
    let bend = preset.bend.sensor.expect("the heat stays");
    assert!(
        !sensor::is_damaged(&bend),
        "an intact array writes no defect: {bend:?}"
    );
    assert_eq!(bend.temperature_c, both.bend.temperature_c);
    let text = presets::to_toml(&preset).expect("serialises");
    assert!(
        !text.contains("per_mpix") && !text.contains("trap_capacity_e"),
        "{text}"
    );
    let mut reloaded = both.clone();
    reloaded.load(&preset);
    assert!(reloaded.enabled && !reloaded.damaged);
    assert_eq!(reloaded.bend, both.bend, "the defects wait for the switch");

    let neither = SensorBendPanel {
        enabled: false,
        damaged: false,
        ..both
    };
    assert!(
        written(|preset| neither.apply(preset))
            .bend
            .sensor
            .is_none(),
        "a stock, intact sensor writes no section"
    );

    // A trap capacity alone counts as damage, so it round-trips with its switch.
    let capacity_only = SensorBend {
        trap_capacity_e: Some(800.0),
        ..SensorBend::default()
    };
    assert!(sensor::is_damaged(&capacity_only) && !capacity_only.has_defects());
    let preset = written(|preset| preset.bend.sensor = Some(capacity_only));
    let loaded = SensorBendPanel::from_preset(&preset);
    assert!(loaded.damaged && !loaded.enabled);
    let mut again = preset.clone();
    loaded.apply(&mut again);
    assert_eq!(again, preset);
}

#[test]
fn the_damage_readout_counts_this_units_defects() {
    let camera = camera();
    assert_eq!(
        sensor::defect_count(&camera, &SensorBend::default()),
        Some(DefectCount::default())
    );
    assert_eq!(
        sensor::damage_readout(&camera, &SensorBend::default()),
        "No defect on this unit's sensor."
    );
    let megapixels = f64::from(camera.sensor.native_width * camera.sensor.native_height) * 1e-6;
    let dense = SensorBend {
        dead_columns_per_mpix: 10.0,
        hot_columns_per_mpix: 10.0,
        trap_columns_per_mpix: 10.0,
        dead_clusters_per_mpix: 10.0,
        hot_clusters_per_mpix: 10.0,
        ..SensorBend::default()
    };
    let count = sensor::defect_count(&camera, &dense).expect("the core accepts the densities");
    let expected = 10.0 * megapixels;
    for (kind, found) in [
        ("dead columns", count.dead_columns),
        ("hot columns", count.hot_columns),
        ("trap columns", count.trap_columns),
    ] {
        let found = found as f64;
        assert!(
            (found - expected).abs() < 4.0 * expected.sqrt(),
            "{kind}: {found} on the native sensor, about {expected:.0} expected at 10 per MP"
        );
    }
    // A cluster has 3.8 photosites on average, some clusters overlapping.
    for (kind, found) in [("dead", count.dead_sites), ("hot", count.hot_sites)] {
        let clusters = found as f64 / 3.8;
        assert!(
            (clusters - expected).abs() < 0.35 * expected,
            "{kind} clusters: {found} photosites, about {expected:.0} clusters expected"
        );
    }
    let fewer = sensor::defect_count(
        &camera,
        &SensorBend {
            dead_columns_per_mpix: 1.0,
            ..dense
        },
    )
    .expect("accepted");
    assert!(
        fewer.dead_columns < count.dead_columns && fewer.hot_columns == count.hot_columns,
        "each density places its own kind: {fewer:?} against {count:?}"
    );
    let text = sensor::damage_readout(&camera, &dense);
    assert!(
        text.starts_with("On this unit's 2272 × 1704 sensor: ") && text.contains(" trap columns; "),
        "{text}"
    );

    let density = knob_of(&sensor::DIALS[3]);
    assert_eq!(density.format(0.0), "none");
    assert_eq!(density.format(4.0), "4.00 per MP");
    assert_eq!(density.parse("none"), Some(0.0));
    assert!(
        density.log && (density.smallest - 0.1).abs() < 1e-12,
        "none, then 0.1 per MP upward"
    );
    let capacity = knob_of(&sensor::TRAP_CAPACITY);
    assert_eq!(capacity.format(4000.0), "4000 e");
    for value in [0.1, 1.0, 100.0] {
        assert!(density.range.contains(&value));
    }
    let default = sensor::TRAP_CAPACITY.default(&Ranges::new(&camera));
    assert!(capacity.range.contains(&default));
    assert!(capacity.range.contains(&camera.sensor.full_well_e));
}

#[test]
fn the_trap_capacity_shown_dimmed_is_the_cores_default() {
    let scene = scene(96, 72);
    let traps = |capacity_e: Option<f64>| {
        let mut preset = Preset::new("a520");
        preset.bend.sensor = Some(SensorBend {
            trap_columns_per_mpix: 60.0,
            trap_capacity_e: capacity_e,
            ..SensorBend::default()
        });
        render(&preset, &scene)
    };
    let default = traps(None);
    let dimmed = sensor::TRAP_CAPACITY.default(&Ranges::new(&camera()));
    assert_eq!(
        traps(Some(dimmed)).rgb(),
        default.rgb(),
        "the panel's dimmed capacity renders the bytes of a preset that leaves it out"
    );
    assert_ne!(
        traps(Some(8.0 * dimmed)).rgb(),
        default.rgb(),
        "a larger capacity darkens the trapped columns"
    );
}

#[test]
fn the_mosaic_phase_is_an_override_that_names_the_processors_layout() {
    let camera = camera();
    assert_eq!(camera.sensor.cfa, Cfa::Rggb);
    let names: Vec<String> = isp::PHASES
        .iter()
        .map(|&phase| isp::believed_cfa(&camera, phase).to_string())
        .collect();
    assert_eq!(names, ["RGGB", "GRBG", "GBRG", "BGGR"]);
    assert_eq!(
        isp::believed_cfa(&camera, [0, 0]),
        camera.sensor.cfa,
        "in step, the processor reads the sensor's own layout"
    );
    assert!(isp::phase_readout(&camera, [0, 0]).ends_with("in step."));
    assert!(
        isp::phase_readout(&camera, [1, 0]).contains("as GRBG, a column off"),
        "{}",
        isp::phase_readout(&camera, [1, 0])
    );
    assert!(isp::phase_readout(&camera, [0, 1]).contains("as GBRG, a row off"));
    assert!(isp::phase_readout(&camera, [1, 1]).contains("red and blue swap"));

    let mut preset = Preset::new("a520");
    isp::set_phase(&mut preset.isp, Some([0, 1]));
    assert_eq!(
        preset.isp,
        Some(IspOverride {
            cfa_phase: Some([0, 1]),
            ..IspOverride::default()
        })
    );
    let text = presets::to_toml(&through_toml(&preset)).expect("serialises");
    assert!(text.contains("cfa_phase = [0, 1]"), "{text}");
    assert!(Stage::Processor.is_bent(&preset));
    isp::set_wb(&mut preset.isp, Some(vcb_core::isp::WbMode::Auto));
    isp::set_phase(&mut preset.isp, None);
    assert!(preset.isp.is_some(), "the white balance override remains");
    isp::set_wb(&mut preset.isp, None);
    assert!(
        preset.isp.is_none(),
        "resetting the last override removes [isp]"
    );
}

#[test]
fn the_jpeg_quality_is_a_readout_override_that_lights_the_jpeg() {
    let camera = camera();
    assert_eq!(
        isp::camera_quality(&camera, Mode::Still),
        Quality::Superfine
    );
    assert_eq!(isp::camera_quality(&camera, Mode::Movie), Quality::Normal);
    assert_eq!(
        readout::QUALITIES.map(|(quality, _)| quality),
        Quality::ALL,
        "one choice per table of the camera, finest first"
    );

    let mut preset = Preset::new("a520");
    preset.readout.jpeg = Some(Quality::Normal);
    let text = presets::to_toml(&through_toml(&preset)).expect("serialises");
    assert!(text.contains("jpeg = \"normal\""), "{text}");
    let lit: Vec<Stage> = Stage::ALL
        .into_iter()
        .filter(|stage| stage.is_bent(&preset))
        .collect();
    assert_eq!(lit, [Stage::Jpeg], "a picked quality lights the JPEG alone");
    assert_eq!(
        Stage::Jpeg.panel(&preset),
        PanelId::Readout,
        "the quality is set in the readout panel"
    );
    assert!(
        Stage::Jpeg.hover(&preset).contains("Readout panel"),
        "{}",
        Stage::Jpeg.hover(&preset)
    );
    preset.bend.memory = Some(MemoryBend {
        reaches_jpeg: true,
        ..MemoryBend::default()
    });
    assert_eq!(
        Stage::Jpeg.panel(&preset),
        PanelId::Memory,
        "a bent compressed buffer comes first"
    );

    // The quality survives the panels, which leave [readout] to the preset.
    let mut rebuilt = preset.clone();
    Panels::from_preset(&preset).apply(&mut rebuilt);
    assert_eq!(rebuilt.readout.jpeg, Some(Quality::Normal));
}

#[test]
fn the_new_presets_round_trip_byte_for_byte_and_open_their_controls() {
    for name in ["a520-zipper", "a520-broken-panel", "a520-tourist"] {
        let preset = shipped(name);
        let panels = Panels::from_preset(&preset);
        let mut rebuilt = preset.clone();
        panels.apply(&mut rebuilt);
        assert_eq!(
            presets::to_toml(&rebuilt).expect("serialises"),
            presets::to_toml(&preset).expect("serialises"),
            "{name} round-trips through the panels byte for byte"
        );
        assert!(preset.description.is_some(), "{name} carries a description");
        match name {
            "a520-zipper" => {
                assert!(
                    preset
                        .isp
                        .as_ref()
                        .is_some_and(|isp| isp.cfa_phase.is_some())
                );
                assert!(Stage::Processor.is_bent(&preset));
            }
            "a520-broken-panel" => {
                assert!(panels.sensor.damaged && !panels.sensor.enabled);
                assert!(Stage::Sensor.is_bent(&preset));
            }
            _ => {
                assert!(
                    panels.optics.lens && !panels.optics.enabled,
                    "the tourist's lens is bent and its filter seated"
                );
                assert!(preset.readout.jpeg.is_some());
                assert!(Stage::Scene.is_bent(&preset) && Stage::Jpeg.is_bent(&preset));
            }
        }
    }
}

/// Text painted in one pass, with where it starts.
#[derive(Debug, Clone)]
struct Painted {
    text: String,
    pos: Pos2,
}

/// Collects the text shapes in `shape`, nested ones included.
fn collect(shape: &Shape, out: &mut Vec<Painted>) {
    match shape {
        Shape::Text(text) => out.push(Painted {
            text: text.galley.text().to_owned(),
            pos: text.pos + text.galley.rect.min.to_vec2(),
        }),
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, out)),
        _ => {}
    }
}

/// A context drawing one panel, as the inspector would, without a renderer.
struct Pass {
    ctx: egui::Context,
    time: f64,
}

impl Pass {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            time: 0.0,
        }
    }

    /// Draws `panel` once with `events`; returns what it painted and its edit.
    fn run(
        &mut self,
        events: Vec<Event>,
        panel: &mut dyn FnMut(&mut Ui) -> Edit,
    ) -> (Vec<Painted>, Edit) {
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(700.0, 1400.0))),
            time: Some(self.time),
            events,
            ..RawInput::default()
        };
        let mut edit = Edit::default();
        let mut output = self.ctx.run_ui(input, |ui| {
            ui.spacing_mut().slider_width = panels_mod::SLIDER_WIDTH;
            edit = panel(ui);
        });
        output.textures_delta.clear();
        let mut painted = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut painted);
        }
        (painted, edit)
    }

    /// Clicks the painted text `text`, the last of that text on the panel; returns the click's edit.
    fn click(
        &mut self,
        painted: &[Painted],
        text: &str,
        panel: &mut dyn FnMut(&mut Ui) -> Edit,
    ) -> Edit {
        let target = painted
            .iter()
            .filter(|shape| shape.text == text)
            .max_by(|a, b| a.pos.y.total_cmp(&b.pos.y))
            .unwrap_or_else(|| panic!("\"{text}\" is painted: {:?}", texts(painted)));
        let pos = target.pos + egui::vec2(3.0, 4.0);
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (_, mut edit) = self.run(vec![Event::PointerMoved(pos), press(true)], panel);
        edit |= self.run(vec![press(false)], panel).1;
        edit
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        let mut output = self.ctx.run_ui(RawInput::default(), |_| {});
        output.textures_delta.clear();
    }
}

fn texts(painted: &[Painted]) -> Vec<&str> {
    painted.iter().map(|shape| shape.text.as_str()).collect()
}

fn shows(painted: &[Painted], text: &str) -> bool {
    painted.iter().any(|shape| shape.text == text)
}

#[test]
fn the_optics_and_sensor_panels_draw_their_new_blocks() {
    let camera = camera();
    let mut optics = OpticsPanel::from_preset(&shipped("a520-tourist"));
    let mut pass = Pass::new();
    let ranges = Ranges::new(&camera);
    let (painted, _) = pass.run(Vec::new(), &mut |ui| {
        optics.show(ui, &mut Bench::new(&ranges, Band::Broken, None), &camera)
    });
    for text in [
        "IR-cut filter seated",
        "Lens",
        "Lens reassembled",
        "Red shift",
        "Blue shift",
        "Decentre x",
        "Decentre y",
    ] {
        assert!(shows(&painted, text), "\"{text}\" in {:?}", texts(&painted));
    }
    assert!(
        painted
            .iter()
            .any(|shape| shape.text.starts_with("At the far corner, red ")),
        "the lens readout: {:?}",
        texts(&painted)
    );

    let mut sensor = SensorBendPanel::from_preset(&shipped("a520-broken-panel"));
    let (painted, _) = pass.run(Vec::new(), &mut |ui| {
        sensor.show(ui, &mut Bench::new(&ranges, Band::Broken, None), &camera)
    });
    for text in [
        "Sensor stock",
        "Damaged array",
        "Array damaged",
        "Dead columns",
        "Hot columns",
        "Trap columns",
        "Trap capacity",
        "Dead clusters",
        "Hot clusters",
    ] {
        assert!(shows(&painted, text), "\"{text}\" in {:?}", texts(&painted));
    }
    assert!(
        painted.iter().any(|shape| shape
            .text
            .starts_with("On this unit's 2272 × 1704 sensor: ")),
        "the damage readout: {:?}",
        texts(&painted)
    );
}

#[test]
fn a_click_picks_and_resets_the_jpeg_quality_and_the_mosaic_phase() {
    let camera = camera();
    let mut preset = Preset::new("a520");
    let mut panel = ReadoutPanel::default();
    let mut pass = Pass::new();
    let mut draw = |ui: &mut Ui| panel.show(ui, &mut preset, &camera, None, None);
    let (painted, _) = pass.run(Vec::new(), &mut draw);
    for text in ["JPEG quality", "Superfine", "Fine", "Normal"] {
        assert!(shows(&painted, text), "\"{text}\" in {:?}", texts(&painted));
    }
    let edit = pass.click(&painted, "Normal", &mut draw);
    assert!(edit.changed, "picking a quality is an edit");
    drop(draw);
    assert_eq!(preset.readout.jpeg, Some(Quality::Normal));
    assert_eq!(
        presets::from_toml(&presets::to_toml(&preset).expect("serialises"))
            .expect("parses")
            .readout
            .jpeg,
        Some(Quality::Normal),
        "the picked quality is saved with the preset"
    );
    let mut draw = |ui: &mut Ui| panel.show(ui, &mut preset, &camera, None, None);
    let (painted, _) = pass.run(Vec::new(), &mut draw);
    let edit = pass.click(&painted, "↺", &mut draw);
    assert!(edit.changed, "the reset is an edit");
    drop(draw);
    assert_eq!(
        preset.readout.jpeg, None,
        "the reset returns the camera's quality"
    );

    let mut preset = Preset::new("a520");
    let ranges = Ranges::new(&camera);
    let mut draw = |ui: &mut Ui| {
        let mut bench = Bench::new(&ranges, Band::Broken, None);
        isp::show(ui, &mut bench, &mut preset, &camera, 2272.0, false)
    };
    let (painted, _) = pass.run(Vec::new(), &mut draw);
    for text in [
        "Mosaic phase",
        "RGGB",
        "GRBG",
        "GBRG",
        "BGGR",
        "Superfine, the camera's",
    ] {
        assert!(shows(&painted, text), "\"{text}\" in {:?}", texts(&painted));
    }
    let edit = pass.click(&painted, "GRBG", &mut draw);
    assert!(edit.changed);
    drop(draw);
    assert_eq!(
        preset.isp.as_ref().and_then(|isp| isp.cfa_phase),
        Some([1, 0]),
        "GRBG is the layout one column on"
    );
    preset.readout.jpeg = Some(Quality::Fine);
    let mut draw = |ui: &mut Ui| {
        let mut bench = Bench::new(&ranges, Band::Broken, None);
        isp::show(ui, &mut bench, &mut preset, &camera, 2272.0, false)
    };
    let (painted, _) = pass.run(Vec::new(), &mut draw);
    assert!(
        shows(&painted, "Fine, from the preset"),
        "the encoder shows the preset's quality: {:?}",
        texts(&painted)
    );
    assert!(
        painted
            .iter()
            .any(|shape| shape.text.contains("as GRBG, a column off")),
        "the hint names the layout the processor reads: {:?}",
        texts(&painted)
    );
}

/// A knob's name and the change of the preset it makes.
type Turn = (&'static str, fn(&mut Preset));

/// A small running job at match-input resolution with every stage 22 control set.
fn bent_job() -> Job {
    let mut preset = Preset::new("a520");
    preset.seed = 3;
    preset.readout.resolution = Resolution::MatchInput;
    preset.readout.jpeg = Some(Quality::Fine);
    lens_panel().apply(&mut preset);
    damaged_panel().apply(&mut preset);
    isp::set_phase(&mut preset.isp, Some([1, 1]));
    Job {
        generation: 1,
        scene: Arc::new(scene(128, 96)),
        camera: Arc::new(camera()),
        preset,
        preview: false,
        power_cycle: 0,
        time_s: 0.0,
    }
}

#[test]
fn turning_the_new_knobs_keeps_the_camera_running() {
    let mut renderer = Renderer::default();
    let mut job = bent_job();
    let first = renderer
        .render(&job)
        .outcome
        .expect("the bent camera renders");
    assert_eq!(first.reconfigured, Reconfigured::Rebuilt, "a new simulator");
    let kept = Reconfigured::Kept {
        bus_reset: false,
        servo_reset: false,
    };
    let turns: [Turn; 9] = [
        ("the red shift", |p| {
            if let Some(optics) = p.bend.optics.as_mut() {
                optics.lateral_ca_frac = Some([0.008, -0.0025]);
            }
        }),
        ("the axis", |p| {
            if let Some(optics) = p.bend.optics.as_mut() {
                optics.decentre_frac = [-0.5, 0.2];
            }
        }),
        ("the dead columns", |p| {
            if let Some(sensor) = p.bend.sensor.as_mut() {
                sensor.dead_columns_per_mpix = 6.0;
            }
        }),
        ("the trap capacity", |p| {
            if let Some(sensor) = p.bend.sensor.as_mut() {
                sensor.trap_capacity_e = None;
            }
        }),
        ("the hot clusters", |p| {
            if let Some(sensor) = p.bend.sensor.as_mut() {
                sensor.hot_clusters_per_mpix = 20.0;
            }
        }),
        ("the mosaic phase", |p| {
            isp::set_phase(&mut p.isp, Some([0, 1]));
        }),
        ("the mosaic phase's reset", |p| {
            isp::set_phase(&mut p.isp, None);
        }),
        ("the JPEG quality", |p| {
            p.readout.jpeg = Some(Quality::Normal);
        }),
        ("the damaged array's switch", |p| p.bend.sensor = None),
    ];
    for (index, (name, turn)) in turns.into_iter().enumerate() {
        turn(&mut job.preset);
        job.generation += 1;
        let output = renderer.render(&job).outcome.expect("renders");
        assert_eq!(
            output.reconfigured, kept,
            "turning {name} keeps every buffer and state, so the status line reports no circuit reset"
        );
        assert_eq!(output.index, index as u64 + 1, "{name}: the next frame");
    }
}
