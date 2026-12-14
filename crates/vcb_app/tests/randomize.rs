//! The randomizer in the app: knobs read the core's range table, rolls, dice, resets, back.
//!
//! Every knob the panels draw takes its bounds and scale from the camera's range table,
//! and every shipped preset lies within its knobs. A new camera, a family and a block
//! roll as the core rolls them and apply through the preset path; a block's dice changes
//! its own fields and nothing else; a reset takes the block out; Back and Forward trade
//! the preset before and after a roll; the gallery and the preset picker work with a
//! rolled, unsaved preset loaded.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::App as _;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};
use vcb_app::app::{App, Command, Setup};
use vcb_app::panels::optics::lens_bent;
use vcb_app::panels::sensor::is_damaged;
use vcb_app::panels::{self, Block, Target};
use vcb_app::presets::{self, Current};
use vcb_app::roll::{self, History, Request, Scope, Step};
use vcb_core::isp::{AeMode, WbMode};
use vcb_core::preset::{
    AddressFault, DataFault, FaultKind, IspOverride, MemoryBend, OpticsBend, Resolution, SensorBend,
};
use vcb_core::random::{self, Band, Family, Number, Ranges, Scale, Section};
use vcb_core::{Camera, Frame, Preset};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn camera() -> Camera {
    presets::load_camera(&root().join("cameras"), "a520").expect("the A520 camera file")
}

/// The scratch folder of this test binary, with a subfolder `name` emptied for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("vcb_app_randomize")
        .join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("old scratch folder removed");
    }
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

/// A small gradient photo in `dir`.
fn photo(dir: &Path) -> PathBuf {
    let path = dir.join("gradient.png");
    let (width, height) = (96, 72);
    let rgb = (0..width * height)
        .flat_map(|i| {
            let x = (i % width * 255 / width) as u8;
            [x, 140, 255 - x]
        })
        .collect();
    vcb_io::write_frame(
        &path,
        &Frame::from_rgb(width, height, rgb),
        vcb_io::Format::Png,
    )
    .expect("the photo is written");
    path
}

/// The clean camera at match-input resolution, so that renders of the small photo are quick.
fn quick(dir: &Path) -> PathBuf {
    let mut preset = Preset::new("a520");
    preset.seed = 1;
    preset.readout.resolution = Resolution::MatchInput;
    let path = dir.join("a520-quick.toml");
    std::fs::write(&path, presets::to_toml(&preset).expect("serialises")).expect("written");
    path
}

/// A preset folder with two shipped presets, for the gallery and the picker.
fn folder(dir: &Path) -> PathBuf {
    let presets = dir.join("presets");
    std::fs::create_dir_all(&presets).expect("preset folder");
    for name in ["a520-hpf", "a520-clean"] {
        std::fs::copy(
            root().join("presets").join(format!("{name}.toml")),
            presets.join(format!("{name}.toml")),
        )
        .expect("copied");
    }
    presets
}

/// Text painted in one pass: the text, its rectangle, and whether it is visible.
#[derive(Debug, Clone)]
struct Painted {
    text: String,
    rect: Rect,
    visible: bool,
}

/// Collects the text shapes in `shape`, nested ones included.
fn collect(shape: &Shape, clip: Rect, out: &mut Vec<Painted>) {
    match shape {
        Shape::Text(text) => {
            let rect = text.galley.rect.translate(text.pos.to_vec2());
            out.push(Painted {
                text: text.galley.text().to_owned(),
                rect,
                visible: clip.contains(rect.center()),
            });
        }
        Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, clip, out)),
        _ => {}
    }
}

/// Left edge of the inspector in the 1400-point window, with room to spare, in points.
const INSPECTOR_LEFT: f32 = 900.0;

/// The app and the context it draws into, as the window would hold them.
struct Window {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
    time: f64,
}

impl Window {
    /// The app with the small photo open, the quick preset applied, and `presets_dir` listed.
    fn new(name: &str) -> Self {
        let dir = scratch(name);
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = App::with_setup(
            &cc,
            Setup {
                path: Some(photo(&dir)),
                camera_dir: root().join("cameras"),
                presets_dir: folder(&dir),
                screenshot: None,
            },
        );
        let mut window = Self {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            time: 0.0,
        };
        window.until("the photo opens", App::has_source);
        window.command(Command::Preset(quick(&dir)));
        window
    }

    /// Runs one logic and ui pass with `events`; returns what it painted.
    fn pass(&mut self, events: Vec<Event>) -> Vec<Painted> {
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1400.0, 900.0))),
            time: Some(self.time),
            events,
            ..RawInput::default()
        };
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(input, |ui| {
            app.logic(ui.ctx(), frame);
            app.ui(ui, frame);
        });
        output.textures_delta.clear();
        let mut painted = Vec::new();
        for clipped in &output.shapes {
            collect(&clipped.shape, clipped.clip_rect, &mut painted);
        }
        painted
    }

    /// Carries out `command`, then runs a pass.
    fn command(&mut self, command: Command) -> Vec<Painted> {
        self.app.command(&self.ctx, command);
        self.pass(Vec::new())
    }

    /// Runs passes until the scroll animations have settled; returns what the last painted.
    fn settle(&mut self) -> Vec<Painted> {
        let mut painted = Vec::new();
        for _ in 0..12 {
            painted = self.pass(Vec::new());
        }
        painted
    }

    /// Runs passes until `done` holds, failing with `what` after a few minutes.
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) -> Vec<Painted> {
        let deadline = Instant::now() + Duration::from_mins(4);
        loop {
            let painted = self.pass(Vec::new());
            if done(&self.app) {
                return painted;
            }
            assert!(Instant::now() < deadline, "timed out waiting until {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Presses the primary button at `pos` and lets go, as a click does.
    fn click_at(&mut self, pos: Pos2) -> Vec<Painted> {
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.pass(vec![Event::PointerMoved(pos), button(true)]);
        self.pass(vec![button(false)]);
        self.pass(Vec::new())
    }

    /// Presses `key` with `modifiers`, then runs a pass.
    fn press(&mut self, key: Key, modifiers: Modifiers) -> Vec<Painted> {
        self.pass(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
        self.pass(Vec::new())
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // Hand the uploaded textures to a pass, as a renderer would, before the context goes.
        let mut output = self.ctx.run_ui(RawInput::default(), |_| {});
        output.textures_delta.clear();
    }
}

/// The visible texts of `painted` with their positions, for a failure message.
fn on_screen(painted: &[Painted]) -> Vec<String> {
    painted
        .iter()
        .filter(|shape| shape.visible)
        .map(|shape| {
            format!(
                "{} @ {:.0},{:.0}",
                shape.text, shape.rect.min.x, shape.rect.min.y
            )
        })
        .collect()
}

/// Whether `text` is painted where the user sees it.
fn shows(painted: &[Painted], text: &str) -> bool {
    painted
        .iter()
        .any(|shape| shape.visible && shape.text == text)
}

/// A preset whose panels draw every knob: the processor's servos on, marginal SDRAM contacts.
///
/// The bend panels draw their knobs whether the bend is on or off; the rows a setting
/// hides are the servos' lags, the exposure target and the marginal contacts' knobs.
fn every_knob() -> Preset {
    let mut preset = Preset::new("a520");
    preset.readout.resolution = Resolution::MatchInput;
    preset.isp = Some(IspOverride {
        wb: Some(WbMode::Servo),
        ae_mode: Some(AeMode::Servo),
        ..IspOverride::default()
    });
    preset.bend.memory = Some(MemoryBend {
        faults: vec![AddressFault {
            pin: 4,
            kind: FaultKind::Low,
            with: None,
            on_frac: Some(0.3),
            switch_hz: Some(4.0),
        }],
        data_faults: vec![DataFault {
            pin: 3,
            kind: FaultKind::High,
            with: None,
            on_frac: Some(0.2),
            switch_hz: Some(8.0),
        }],
        ..MemoryBend::default()
    });
    preset
}

/// The fields of the `[drift]` section, whose ranges the table holds apart from its sections.
const DRIFT_KEYS: [&str; 3] = ["drift.wander_frac", "drift.speed_hz", "drift.jog_hz"];

/// The numeric fields of the range table, the `[drift]` section's among them.
fn numeric_keys(ranges: &Ranges) -> BTreeSet<&'static str> {
    ranges
        .iter()
        .filter(|range| range.number().is_some())
        .map(random::Range::key)
        .chain(DRIFT_KEYS)
        .collect()
}

/// The numeric range of the field `key`: the table's, or for `[drift]` its drift ranges.
fn number(ranges: &Ranges, key: &str) -> Option<Number> {
    let drift = ranges.drift();
    match key {
        "drift.wander_frac" => Some(drift.wander_frac),
        "drift.speed_hz" => Some(drift.speed_hz),
        "drift.jog_hz" => Some(drift.jog_hz),
        _ => ranges.get(key).and_then(random::Range::number).copied(),
    }
}

#[test]
fn every_knob_the_panels_draw_reads_its_range_from_the_table() {
    let camera = camera();
    let ranges = Ranges::new(&camera);
    let dir = scratch("every-knob");
    let path = dir.join("every-knob.toml");
    std::fs::write(&path, presets::to_toml(&every_knob()).expect("serialises")).expect("written");
    let mut window = Window::new("every-knob-window");
    window.command(Command::Preset(path));
    window.settle();
    let drawn = window.app.knobs().to_vec();
    assert!(!drawn.is_empty(), "the panels drew their knobs");

    let mut seen = BTreeSet::new();
    for knob in &drawn {
        let number = number(&ranges, knob.key)
            .unwrap_or_else(|| panic!("the knob {} has a numeric range in the table", knob.key));
        // The knob's travel, taken back to the file's units, is the table's.
        let ends = [
            knob.knob.scale.store(*knob.knob.range.start()),
            knob.knob.scale.store(*knob.knob.range.end()),
        ];
        let (low, high) = (ends[0].min(ends[1]), ends[0].max(ends[1]));
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * b.abs().max(1.0);
        assert!(
            close(low, number.min) && close(high, number.max),
            "{}: the knob spans {low} to {high}, the table {} to {}",
            knob.key,
            number.min,
            number.max
        );
        let log = matches!(number.scale, Scale::Log { .. } | Scale::LogLoss { .. });
        assert_eq!(knob.knob.log, log, "{}: the knob's scale", knob.key);
        if let Scale::Log { smallest } = number.scale {
            let shown = knob.knob.scale.store(knob.knob.smallest);
            assert!(
                *knob.knob.range.start() > 0.0 || close(shown, smallest),
                "{}: the smallest step {shown} against the table's {smallest}",
                knob.key
            );
        }
        // The default the knob shows dimmed lies on its travel.
        assert!(
            knob.knob
                .range
                .contains(&knob.knob.scale.show(number.default)),
            "{}: the default {} lies on the knob",
            knob.key,
            number.default
        );
        assert!(
            !knob.knob.unit.trim().is_empty(),
            "{} shows a unit",
            knob.key
        );
        seen.insert(knob.key);
    }
    let missing: Vec<&str> = numeric_keys(&ranges)
        .into_iter()
        .filter(|key| !seen.contains(key))
        .collect();
    assert!(
        missing.is_empty(),
        "every numeric field of the table has a knob on the panels; none for {missing:?}"
    );
}

#[test]
fn the_panels_dials_name_every_numeric_field_and_nothing_else() {
    let ranges = Ranges::new(&camera());
    let named: BTreeSet<&str> = panels::dials().iter().map(|dial| dial.key).collect();
    for dial in panels::dials() {
        assert!(
            number(&ranges, dial.key).is_some(),
            "{} names a numeric field of the table",
            dial.key
        );
    }
    assert_eq!(named, numeric_keys(&ranges));
}

/// Collects the numeric leaves of `value` under `key` as `(key, value)`.
///
/// Tables extend the key with a dot; an array of numbers gives each element its index,
/// `bend.optics.decentre_frac[1]`; an array of tables gives its elements the array's key,
/// `bend.memory.faults.pin`, as the range table writes them.
fn leaves(key: &str, value: &toml::Value, out: &mut Vec<(String, f64)>) {
    let join = |name: &str| {
        if key.is_empty() {
            name.to_owned()
        } else {
            format!("{key}.{name}")
        }
    };
    match value {
        toml::Value::Table(table) => {
            for (name, value) in table {
                leaves(&join(name), value, out);
            }
        }
        toml::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                match item {
                    toml::Value::Table(_) => leaves(key, item, out),
                    _ => leaves(&format!("{key}[{index}]"), item, out),
                }
            }
        }
        toml::Value::Float(number) => out.push((key.to_owned(), *number)),
        toml::Value::Integer(number) => out.push((key.to_owned(), *number as f64)),
        _ => {}
    }
}

#[test]
fn every_shipped_preset_loads_within_its_knobs() {
    let camera = camera();
    let ranges = Ranges::new(&camera);
    let mut checked = 0;
    for entry in presets::discover(&root().join("presets")).expect("the preset folder") {
        let preset = presets::load_preset(&entry.path).expect("a shipped preset loads");
        let value: toml::Value =
            toml::from_str(&presets::to_toml(&preset).expect("serialises")).expect("parses");
        let mut found = Vec::new();
        leaves("", &value, &mut found);
        for (key, number) in found {
            // A field of an array of numbers shares the range of its array when the table
            // has no range per element, as the pins of a bus bend do.
            let range = ranges
                .get(&key)
                .or_else(|| ranges.get(key.split('[').next().unwrap_or(&key)));
            let Some(range) = range else {
                assert!(
                    !key.starts_with("bend."),
                    "{}: the bend field {key} has no range in the table",
                    entry.name
                );
                continue;
            };
            let Some(knob) = range.number() else {
                continue;
            };
            assert!(
                knob.contains(number),
                "{}: {key} = {number} lies outside its knob, {} to {}",
                entry.name,
                knob.min,
                knob.max
            );
            checked += 1;
        }
    }
    assert!(checked > 100, "the presets hold many values: {checked}");
}

/// Whether `block` is switched on in `preset`, as its panel would load it.
fn is_on(block: Block, preset: &Preset) -> bool {
    let optics = preset.bend.optics;
    let sensor = preset.bend.sensor;
    match block {
        Block::Filter => optics.is_some_and(|optics| optics.ir_cut_pulled_frac > 0.0),
        Block::Lens => optics.is_some_and(|optics| lens_bent(&optics)),
        Block::SensorBend => sensor
            .is_some_and(|sensor| sensor.temperature_c.is_some() || sensor.substrate_v.is_some()),
        Block::Damage => sensor.is_some_and(|sensor| is_damaged(&sensor)),
        _ => block.section().is_set(preset),
    }
}

/// `preset` without `block`'s fields, the sections it shares left as they are.
///
/// A shared section left with nothing set is removed, so that a block rolled into a
/// preset without the section compares equal to the preset.
fn without(block: Block, preset: &Preset) -> Preset {
    let mut preset = preset.clone();
    match block {
        Block::Filter => {
            if let Some(optics) = &mut preset.bend.optics {
                let fresh = OpticsBend::default();
                optics.ir_cut_pulled_frac = 0.0;
                optics.nir_weights = fresh.nir_weights;
                optics.foliage_nir = fresh.foliage_nir;
                optics.nir_scale = fresh.nir_scale;
            }
        }
        Block::Lens => {
            if let Some(optics) = &mut preset.bend.optics {
                optics.lateral_ca_frac = None;
                optics.decentre_frac = [0.0, 0.0];
            }
        }
        Block::SensorBend => {
            if let Some(sensor) = &mut preset.bend.sensor {
                sensor.temperature_c = None;
                sensor.substrate_v = None;
            }
            preset.sensor = None;
        }
        Block::Damage => {
            if let Some(sensor) = &mut preset.bend.sensor {
                *sensor = SensorBend {
                    temperature_c: sensor.temperature_c,
                    substrate_v: sensor.substrate_v,
                    ..SensorBend::default()
                };
            }
        }
        _ => preset = random::clear(&preset, block.section()),
    }
    let bare = OpticsBend {
        ir_cut_pulled_frac: 0.0,
        ..OpticsBend::default()
    };
    if preset.bend.optics == Some(bare) {
        preset.bend.optics = None;
    }
    if preset.bend.sensor == Some(SensorBend::default()) {
        preset.bend.sensor = None;
    }
    preset
}

/// Every section rolled into one preset, the wrecked band's.
fn every_section(camera: &Camera) -> Preset {
    let mut preset = Preset::new("a520");
    preset.seed = 5;
    preset.description = Some("A hand-written description.".to_owned());
    for (index, section) in Section::ALL.into_iter().enumerate() {
        preset = random::roll_section(&preset, camera, section, Band::Wrecked, 90 + index as u64);
    }
    preset
}

#[test]
fn every_section_has_a_block_and_every_block_rolls_in_every_band() {
    let blocks: BTreeSet<&str> = Block::ALL
        .iter()
        .map(|block| block.section().name())
        .collect();
    let sections: BTreeSet<&str> = Section::ALL.iter().map(|section| section.name()).collect();
    assert_eq!(
        blocks, sections,
        "a dice reaches every section of the roller"
    );

    let camera = camera();
    let bare = Preset::new("a520");
    for block in Block::ALL {
        for band in Band::ALL {
            for seed in 1..=12 {
                let request = Request {
                    scope: Scope::Block(block),
                    band,
                    seed,
                    hands: false,
                };
                let rolled = roll::roll(&bare, &camera, &request);
                assert!(
                    is_on(block, &rolled),
                    "{block:?} at {band} with seed {seed}: a dice on a switched-off block switches it on"
                );
                rolled
                    .validate()
                    .unwrap_or_else(|error| panic!("{block:?} {band} {seed}: {error}"));
            }
        }
    }
}

#[test]
fn a_blocks_dice_changes_its_own_fields_and_nothing_else() {
    let camera = camera();
    let toml = |preset: &Preset| presets::to_toml(preset).expect("serialises");
    for base in [Preset::new("a520"), every_section(&camera)] {
        for block in Block::ALL {
            for band in Band::ALL {
                for seed in [3, 77] {
                    let request = Request {
                        scope: Scope::Block(block),
                        band,
                        seed,
                        hands: false,
                    };
                    let rolled = roll::roll(&base, &camera, &request);
                    assert!(is_on(block, &rolled), "{block:?} {band} {seed} is on");
                    assert_eq!(
                        toml(&without(block, &rolled)),
                        toml(&without(block, &base)),
                        "{block:?} at {band} with seed {seed} changes its own fields alone"
                    );
                    assert_eq!(
                        roll::roll(&base, &camera, &request),
                        rolled,
                        "the same request rolls the same block"
                    );
                }
            }
        }
    }
}

#[test]
fn the_band_and_the_family_reach_the_core() {
    let camera = camera();
    let base = every_section(&camera);
    for band in Band::ALL {
        for family in Family::ALL {
            let request = Request {
                scope: Scope::Family(family),
                band,
                seed: 11,
                hands: false,
            };
            assert_eq!(
                roll::roll(&base, &camera, &request),
                random::roll_family(&base, &camera, family, band, 11),
                "a family roll of a hand-named preset is the core's, its description kept"
            );
        }
        let request = Request {
            scope: Scope::Camera,
            band,
            seed: 11,
            hands: false,
        };
        let mut expected = random::roll(&camera, 11, random::Scope::All, band);
        let jpeg = expected.readout.jpeg;
        expected.readout = base.readout;
        expected.readout.jpeg = jpeg;
        expected.scene = base.scene;
        assert_eq!(
            roll::roll(&base, &camera, &request),
            expected,
            "a new camera is the core's roll with the session's readout and scene"
        );
    }

    // A family roll of a rolled camera describes it anew under its name.
    let rolled = random::roll(&camera, 21, random::Scope::All, Band::Broken);
    let name = random::name(&rolled).expect("a rolled name").to_owned();
    let request = Request {
        scope: Scope::Family(Family::Power),
        band: Band::Wrecked,
        seed: 4,
        hands: false,
    };
    let next = roll::roll(&rolled, &camera, &request);
    assert!(next.bend.rail.is_some());
    assert_eq!(random::name(&next), Some(name.as_str()));
    assert_eq!(
        next.description,
        Some(random::describe(&next, &name)),
        "the description follows the re-rolled family"
    );

    // Through the window: the bar's band and family reach the roll.
    let mut window = Window::new("band-family");
    window.command(Command::Band(Band::Wrecked));
    let before = window.app.preset().clone();
    window.command(Command::Roll(Scope::Family(Family::Afe)));
    let last = window.app.last_roll().expect("a roll was made");
    assert_eq!(last.request.band, Band::Wrecked);
    assert_eq!(last.request.scope, Scope::Family(Family::Afe));
    assert_eq!(
        window.app.preset(),
        &random::roll_family(
            &before,
            &camera,
            Family::Afe,
            Band::Wrecked,
            last.request.seed
        )
    );
}

#[test]
fn a_new_camera_applies_renders_and_counts_as_unsaved() {
    let mut window = Window::new("new-camera");
    let before = window.app.preset().clone();
    window.command(Command::Roll(Scope::Camera));
    let preset = window.app.preset().clone();
    assert_ne!(preset, before, "the roll replaced the preset");
    let name = random::name(&preset).expect("a rolled camera has a name");
    let stem = random::file_stem(&preset).expect("and a file stem");
    let current = window.app.current();
    assert_eq!(current.name, stem, "the picker shows the rolled name");
    assert!(current.path.is_none(), "Save asks for a file");
    assert!(
        current.is_edited(&preset),
        "a rolled camera counts as unsaved"
    );
    assert_eq!(current.state(&preset), " (unsaved)");
    assert_eq!(
        preset.readout.resolution,
        Resolution::MatchInput,
        "the session's readout stays"
    );
    let seed = window.app.last_roll().expect("the roll").request.seed;
    assert_eq!(preset.seed, seed, "a new camera's noise seed is its roll's");

    let painted = window.until("the rolled camera's full render is on screen", |app| {
        app.awaiting().is_none()
    });
    assert!(window.app.shows_full_render());
    assert!(
        shows(&painted, &format!("{stem} (unsaved)")),
        "the picker names the roll: {:?}",
        on_screen(&painted)
    );
    let description = preset.description.clone().expect("a description");
    assert!(description.starts_with(&format!("{name}: ")));
    assert!(
        painted
            .iter()
            .any(|shape| shape.visible && description.starts_with(shape.text.trim_end_matches('…'))),
        "the description shows beside the picker: {:?}",
        on_screen(&painted)
    );

    // The strip lights what the roll patched in.
    let lit = panels::strip::Stage::ALL
        .into_iter()
        .filter(|stage| stage.is_bent(&preset))
        .count();
    assert!(lit > 0, "a new camera bends some stage");
}

#[test]
fn back_and_forward_trade_the_preset_before_and_after_a_roll() {
    let mut window = Window::new("back");
    let quick = window.app.preset().clone();
    let quick_name = window.app.current().name.clone();
    window.command(Command::Roll(Scope::Camera));
    let rolled = window.app.preset().clone();
    let rolled_name = window.app.current().name.clone();
    window.command(Command::Roll(Scope::Block(Block::Rail)));
    let dice = window.app.preset().clone();
    assert!(dice.bend.rail.is_some());
    assert_eq!(
        window.app.current().name,
        rolled_name,
        "a dice keeps the name"
    );

    window.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(
        window.app.preset(),
        &rolled,
        "Cmd+Z goes back over the dice"
    );
    window.command(Command::Back);
    assert_eq!(
        window.app.preset(),
        &quick,
        "Back again: the preset before the roll"
    );
    assert_eq!(window.app.current().name, quick_name);
    assert_eq!(
        window
            .app
            .history()
            .previous()
            .map(|step| step.current.name.as_str()),
        Some("untitled"),
        "before the quick preset, the camera the app started with"
    );

    window.press(Key::Z, Modifiers::COMMAND.plus(Modifiers::SHIFT));
    assert_eq!(window.app.preset(), &rolled, "Shift+Cmd+Z goes forward");
    assert_eq!(window.app.current().name, rolled_name);
    assert!(window.app.current().is_edited(&rolled), "still unsaved");
    window.command(Command::Forward);
    assert_eq!(window.app.preset(), &dice);
    assert!(!window.app.history().can_forward());

    // A roll after going back forgets what Forward could return to.
    window.command(Command::Back);
    window.command(Command::Roll(Scope::Family(Family::Optics)));
    assert!(!window.app.history().can_forward());
    window.command(Command::Back);
    assert_eq!(window.app.preset(), &rolled);
}

#[test]
fn the_history_keeps_its_steps_and_forgets_the_oldest() {
    let step = |seed: u64| {
        let mut preset = Preset::new("a520");
        preset.seed = seed;
        Step {
            current: Current::unsaved("x", &preset),
            preset,
        }
    };
    let mut history = History::default();
    for seed in 0..(roll::HISTORY as u64 + 10) {
        history.push(step(seed));
    }
    let mut now = step(1000);
    let mut count = 0;
    while history.can_back() {
        now = history.back(now).expect("a step to go back to");
        count += 1;
    }
    assert_eq!(
        count,
        roll::HISTORY,
        "Back reaches as far as the history holds"
    );
    assert_eq!(now.preset.seed, 10, "the oldest steps were forgotten");
    history.push(step(7));
    history.push(step(7));
    assert_eq!(
        history.previous().map(|step| step.preset.seed),
        Some(7),
        "a step equal to the last is kept once"
    );
}

#[test]
fn the_seed_repeats_the_last_roll_from_the_same_preset() {
    let camera = camera();
    let mut window = Window::new("seed");
    let from = window.app.preset().clone();
    window.command(Command::Roll(Scope::Family(Family::Memory)));
    window.command(Command::Reroll(4242));
    let expected = roll::roll(
        &from,
        &camera,
        &Request {
            scope: Scope::Family(Family::Memory),
            band: Band::Broken,
            seed: 4242,
            hands: false,
        },
    );
    assert_eq!(
        window.app.preset(),
        &expected,
        "the typed seed repeats the family roll from the preset it started from"
    );
    assert_eq!(
        window.app.last_roll().map(|last| last.request.seed),
        Some(4242)
    );

    // A new camera from a typed seed is the same camera every time.
    window.command(Command::Roll(Scope::Camera));
    window.command(Command::Reroll(17));
    let first = window.app.preset().clone();
    window.command(Command::Reroll(17));
    assert_eq!(window.app.preset(), &first);
    assert_eq!(
        Some(window.app.current().name.as_str()),
        random::file_stem(&first).as_deref()
    );
}

#[test]
fn a_reset_takes_the_block_out_and_returns_its_fresh_values() {
    let camera = camera();
    let mut window = Window::new("reset");
    for block in Block::ALL {
        window.command(Command::Roll(Scope::Block(block)));
        let rolled = window.app.preset().clone();
        assert!(is_on(block, &rolled), "{block:?} rolled on");
        window.command(Command::Reset(block));
        let reset = window.app.preset().clone();
        assert!(!is_on(block, &reset), "{block:?} is off after its reset");
        assert_eq!(
            presets::to_toml(&without(block, &reset)).expect("serialises"),
            presets::to_toml(&without(block, &rolled)).expect("serialises"),
            "{block:?}'s reset leaves the rest of the preset"
        );
        window.command(Command::Back);
        assert_eq!(
            window.app.preset(),
            &rolled,
            "Back undoes {block:?}'s reset"
        );
        window.command(Command::Reset(block));
    }
    let reset = window.app.preset();
    assert!(reset.isp.is_none() && reset.readout.jpeg.is_none());
    assert!(
        reset.sensor.is_none(),
        "the sensor bend's reset clears the exposure"
    );
    assert_eq!(
        reset.bend.sections().len(),
        0,
        "every block reset: {:?}",
        reset.bend.sections()
    );
    // The fresh values return: a rolled-in rail's values are gone from the panel.
    let panels = panels::Panels::from_preset(reset);
    assert_eq!(panels.rail, panels::rail::RailPanel::default());
    assert_eq!(panels.bus, panels::bus::BusPanel::default());
    let _ = camera;
}

#[test]
fn a_dice_click_rolls_its_block_and_a_reset_click_takes_it_out() {
    let mut window = Window::new("click");
    window.command(Command::Reveal(Target::Block(Block::Rail)));
    let painted = window.settle();
    let title = painted
        .iter()
        .filter(|shape| shape.visible && shape.text == "Power" && shape.rect.min.x > INSPECTOR_LEFT)
        .min_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y))
        .unwrap_or_else(|| panic!("the Power panel's title shows: {:?}", on_screen(&painted)))
        .rect;
    assert!(window.app.preset().bend.rail.is_none());
    // The dice sits just right of the title, half a grid away.
    let dice = egui::pos2(title.max.x + 4.0 + 9.0, title.center().y);
    window.click_at(dice);
    assert!(
        window.app.preset().bend.rail.is_some(),
        "the dice rolled the rail in"
    );
    assert!(matches!(
        window.app.last_roll().map(|last| last.request.scope),
        Some(Scope::Block(Block::Rail))
    ));
    let painted = window.settle();
    let title = painted
        .iter()
        .filter(|shape| shape.visible && shape.text == "Power" && shape.rect.min.x > INSPECTOR_LEFT)
        .min_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y))
        .unwrap_or_else(|| panic!("the Power panel's title shows: {:?}", on_screen(&painted)))
        .rect;
    let reset = painted
        .iter()
        .filter(|shape| {
            shape.visible
                && shape.text == "↺"
                && (shape.rect.center().y - title.center().y).abs() < 8.0
                && shape.rect.min.x > title.max.x
        })
        .min_by(|a, b| a.rect.min.x.total_cmp(&b.rect.min.x))
        .unwrap_or_else(|| panic!("the reset beside the dice: {:?}", on_screen(&painted)))
        .rect;
    window.click_at(reset.center());
    assert!(
        window.app.preset().bend.rail.is_none(),
        "the reset took the rail out"
    );
}

#[test]
fn the_gallery_and_the_picker_work_with_a_rolled_unsaved_preset() {
    let mut window = Window::new("gallery");
    window.command(Command::Roll(Scope::Camera));
    let rolled = window.app.preset().clone();
    let rolled_name = window.app.current().name.clone();

    window.command(Command::Gallery);
    assert!(window.app.gallery().is_open());
    assert_eq!(
        window
            .app
            .gallery()
            .selected()
            .map(|entry| entry.name.as_str()),
        Some("a520-clean"),
        "a rolled preset, in no file, selects the first tile"
    );
    window.press(Key::Enter, Modifiers::NONE);
    assert!(!window.app.gallery().is_open(), "Enter applies and closes");
    assert_eq!(window.app.current().name, "a520-clean");
    assert!(!window.app.current().is_edited(window.app.preset()));
    window.command(Command::Back);
    assert_eq!(
        window.app.preset(),
        &rolled,
        "Back returns the rolled camera"
    );
    assert_eq!(window.app.current().name, rolled_name);

    window.command(Command::Preset(root().join("presets/a520-hpf.toml")));
    assert_eq!(window.app.current().name, "a520-hpf");
    assert!(window.app.preset().bend.bus.is_some());
    window.command(Command::Back);
    assert_eq!(window.app.preset(), &rolled);
    let painted = window.until("the rolled camera renders again", |app| {
        app.awaiting().is_none()
    });
    assert!(
        shows(&painted, &format!("{rolled_name} (unsaved)")),
        "{:?}",
        on_screen(&painted)
    );
}

#[test]
fn a_rolled_preset_saves_and_loads_as_an_ordinary_preset() {
    let camera = camera();
    let dir = scratch("save");
    let rolled = roll::roll(
        &Preset::new("a520"),
        &camera,
        &Request {
            scope: Scope::Camera,
            band: Band::Wrecked,
            seed: 31,
            hands: false,
        },
    );
    let stem = roll::stem(&rolled, 31);
    assert_eq!(Some(stem.clone()), random::file_stem(&rolled));
    let path = dir.join(format!("{stem}.toml"));
    presets::save_preset(&path, &rolled).expect("written");
    assert_eq!(presets::load_preset(&path).expect("read back"), rolled);
    let current = Current::rolled(stem);
    assert!(current.is_edited(&rolled) && current.path.is_none());
}
