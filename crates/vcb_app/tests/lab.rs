//! The gallery's lab: a batch of rolled candidates to apply, keep or discard.
//!
//! A batch fills the grid at the window's opening size, its thumbnails arrive in grid
//! order behind the renders and stay cached, keyed by the candidate rather than a
//! file; a candidate applies through the roll path, so Back returns and it counts as
//! unsaved; Keep writes a preset file that loads, validates and is listed, taking the
//! next free name on a clash; Discard and the batch's own buttons take tiles away; the
//! batch survives closing the gallery; the keys and the filter work as the gallery's.
//!
//! The window tests run the app's real `logic` and `ui` on an `egui::Context` without
//! a renderer, as `tests/gallery.rs` does.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::App as _;
use eframe::egui::{self, Event, Key, Modifiers, Pos2, RawInput, Rect, Shape};
use vcb_app::app::{App, Command, Setup};
use vcb_app::gallery::{BATCH, Gallery, LabAct, Mode};
use vcb_app::presets::{self, Current};
use vcb_app::render::{self, GALLERY_LONG_EDGE, Lane, Renderer, Request as Render, Subject};
use vcb_app::roll::{self, Request, Scope, Step};
use vcb_core::preset::Resolution;
use vcb_core::random::{Band, Family};
use vcb_core::{Camera, Frame, Preset, Scene, Simulator, Timing};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn camera() -> Camera {
    presets::load_camera(&root().join("cameras"), "a520").expect("the A520 camera file")
}

/// The scratch folder of this test binary, with a subfolder `name` emptied for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("vcb_app_lab")
        .join(name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("old scratch folder removed");
    }
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

/// A small 4:3 gradient photo in `dir`.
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

/// A preset folder with two shipped presets.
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

/// The app and the context it draws into, as the window would hold them.
struct Window {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
    time: f64,
    presets_dir: PathBuf,
}

impl Window {
    /// The app at its opening size with the small photo open and the quick preset applied.
    fn new(name: &str) -> Self {
        let dir = scratch(name);
        let presets_dir = folder(&dir);
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let app = App::with_setup(
            &cc,
            Setup {
                path: Some(photo(&dir)),
                camera_dir: root().join("cameras"),
                presets_dir: presets_dir.clone(),
                screenshot: None,
            },
        );
        let mut window = Self {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            time: 0.0,
            presets_dir,
        };
        window.until("the photo opens", App::has_source);
        window.command(Command::Preset(quick(&dir)));
        window.until("the full render", App::shows_full_render);
        window
    }

    fn gallery(&self) -> &Gallery {
        self.app.gallery()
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

    /// Presses `key` alone, then runs a pass.
    fn press(&mut self, key: Key) -> Vec<Painted> {
        self.pass(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        self.pass(Vec::new())
    }

    /// Opens the lab and rolls a batch at the broken band from `seed`.
    fn batch(&mut self, family: Option<Family>, seed: u64) {
        self.command(Command::Band(Band::Broken));
        self.command(Command::Lab(LabAct::Open));
        self.command(Command::Lab(LabAct::Roll {
            family,
            seed: Some(seed),
        }));
    }

    /// Runs passes until every candidate shown has its thumbnail, checking that they
    /// arrive in grid order: at every pass, the candidates with one come first.
    fn fill(&mut self) {
        let deadline = Instant::now() + Duration::from_mins(4);
        loop {
            self.pass(Vec::new());
            let arrived: Vec<bool> = self
                .gallery()
                .shown_candidates()
                .iter()
                .map(|candidate| self.gallery().is_candidate_ready(candidate.id))
                .collect();
            let first_missing = arrived.iter().position(|ready| !ready);
            if let Some(missing) = first_missing {
                assert!(
                    arrived[missing..].iter().all(|ready| !ready),
                    "thumbnails arrive in grid order: {arrived:?}"
                );
            } else {
                return;
            }
            assert!(Instant::now() < deadline, "the batch fills in: {arrived:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The names of the candidates shown, in grid order.
    fn names(&self) -> Vec<String> {
        self.gallery()
            .shown_candidates()
            .iter()
            .map(|candidate| candidate.name.clone())
            .collect()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // Hand the uploaded textures to a pass, as a renderer would, before the context goes.
        let mut output = self.ctx.run_ui(RawInput::default(), |_| {});
        output.textures_delta.clear();
    }
}

/// Whether `text` is painted where the user sees it.
fn shows(painted: &[Painted], text: &str) -> bool {
    painted
        .iter()
        .any(|shape| shape.visible && shape.text == text)
}

#[test]
fn a_batch_fills_the_grid_and_arrives_in_grid_order_and_stays_cached() {
    let mut window = Window::new("batch");
    let from = window.app.preset().clone();
    window.batch(None, 42);
    let gallery = window.gallery();
    assert_eq!(gallery.mode(), Mode::Lab);
    assert_eq!(
        gallery.candidates().len(),
        6,
        "two rows of three landscape tiles fill the lab at the opening size"
    );
    assert_eq!(gallery.batch_size(), 6);
    let camera = camera();
    for (offset, candidate) in gallery.candidates().iter().enumerate() {
        let request = Request {
            scope: Scope::Camera,
            band: Band::Broken,
            seed: 42 + offset as u64,
            hands: false,
        };
        assert_eq!(
            candidate.request, request,
            "each candidate takes the next seed"
        );
        assert_eq!(
            candidate.preset,
            roll::roll(&from, &camera, &request),
            "a candidate is the roll New camera makes with its seed"
        );
        assert_eq!(candidate.name, roll::stem(&candidate.preset, request.seed));
        candidate.preset.validate().expect("a candidate validates");
    }
    let names = window.names();
    let distinct: std::collections::BTreeSet<&String> = names.iter().collect();
    assert_eq!(
        distinct.len(),
        names.len(),
        "every candidate has its own name: {names:?}"
    );
    let painted = window.pass(Vec::new());
    for name in &names {
        assert!(shows(&painted, name), "{name} shows under its tile");
    }

    window.fill();
    let requests = window.gallery().requests();
    for _ in 0..5 {
        window.pass(Vec::new());
    }
    assert_eq!(
        window.gallery().requests(),
        requests,
        "the thumbnails are cached: nothing more is rendered"
    );

    // Closing and opening again keeps the batch, its thumbnails and the lab's mode.
    window.press(Key::Escape);
    assert!(!window.gallery().is_open());
    window.press(Key::G);
    assert!(window.gallery().is_open());
    assert_eq!(
        window.gallery().mode(),
        Mode::Lab,
        "the gallery opens in the lab again"
    );
    assert_eq!(window.names(), names, "the batch survives closing");
    for _ in 0..3 {
        window.pass(Vec::new());
    }
    assert_eq!(window.gallery().requests(), requests, "and its thumbnails");

    // A family's batch holds new cameras of that family alone.
    window.command(Command::Lab(LabAct::Roll {
        family: Some(Family::Power),
        seed: Some(7),
    }));
    for candidate in window.gallery().candidates() {
        assert_eq!(candidate.request.scope, Scope::FamilyCamera(Family::Power));
        assert_eq!(candidate.preset.bend.sections(), ["rail"]);
        assert!(
            candidate.preset.description.is_some(),
            "it has its own name and description"
        );
    }
}

#[test]
fn a_candidates_thumbnail_is_a_background_job_keyed_by_the_candidate() {
    let camera = Arc::new(camera());
    let rgb: Vec<u8> = (0..160 * 120)
        .flat_map(|i| [(i % 160 * 255 / 160) as u8, 90, 200])
        .collect();
    let scene = Arc::new(Scene::from_srgb8(160, 120, &rgb));
    let mut preset = Preset::new("a520");
    preset.seed = 1;
    let from = Step {
        preset: preset.clone(),
        current: Current::unsaved("untitled", &preset),
    };
    let request = Request {
        scope: Scope::Camera,
        band: Band::Wrecked,
        seed: 5,
        hands: false,
    };
    let mut gallery = Gallery::default();
    gallery.open(&[], "a520", "untitled");
    gallery.set_mode(Mode::Lab);
    gallery.roll(&from, &camera, request);
    assert_eq!(
        gallery.candidates().len(),
        BATCH,
        "before its grid is drawn, a batch holds the default count"
    );
    let candidate = gallery.shown_candidates()[0].clone();
    let job = gallery
        .next_request(&camera, &scene)
        .expect("the lab asks for its first thumbnail");
    assert_eq!(
        job.subject,
        Subject::Candidate(candidate.id),
        "a candidate's thumbnail is keyed by the candidate, not a file"
    );
    assert_eq!(job.preset, candidate.preset);
    assert_eq!(
        Render::Thumbnail(job.clone()).lane(),
        Lane::Background,
        "candidates wait behind every preview and full render"
    );
    let output = Renderer::default()
        .thumbnail(&job)
        .outcome
        .expect("the thumbnail renders");
    let full = Timing::derive(&camera, &job.preset, scene.width(), scene.height()).expect("timing");
    let aspect = f64::from(full.output_width) / f64::from(full.output_height);
    let reduced = render::reduce(&scene, aspect, GALLERY_LONG_EDGE);
    let mut fresh = Simulator::builder(((*camera).clone(), render::preview_preset(&job.preset)))
        .input_size(reduced.width(), reduced.height())
        .build()
        .expect("builds");
    assert_eq!(
        output.frame.rgb(),
        fresh.frame(&reduced, 0).rgb(),
        "the thumbnail is the first frame of a fresh camera, as a preset's is"
    );
    // A discarded candidate's thumbnail is not taken in.
    assert!(gallery.discard(candidate.id));
    let reply = Renderer::default().thumbnail(&job);
    let ctx = egui::Context::default();
    assert!(
        !gallery.receive(&ctx, reply),
        "the discarded tile's thumbnail is dropped"
    );
    let mut output = ctx.run_ui(RawInput::default(), |_| {});
    output.textures_delta.clear();
}

#[test]
fn applying_a_candidate_rolls_it_through_the_roll_path_and_back_returns() {
    let mut window = Window::new("apply");
    let before = window.app.preset().clone();
    window.batch(None, 300);
    window.fill();
    // The arrows move the selection; Enter applies.
    window.press(Key::ArrowRight);
    let candidate = window
        .gallery()
        .selected_candidate()
        .expect("a candidate is selected")
        .clone();
    assert_eq!(
        candidate.request.seed, 301,
        "the second candidate is selected"
    );
    window.press(Key::Enter);
    assert!(!window.gallery().is_open(), "applying closes the gallery");
    assert_eq!(window.app.preset(), &candidate.preset);
    assert_eq!(
        window.app.current(),
        &Current::rolled(candidate.name.clone()),
        "an applied candidate counts as unsaved under its rolled name"
    );
    let last = window.app.last_roll().expect("it is the last roll");
    assert_eq!(last.request, candidate.request);
    assert_eq!(
        last.from.preset, before,
        "it rolled from the preset under edit"
    );
    window.until("the candidate's full render", App::shows_full_render);

    window.command(Command::Back);
    assert_eq!(
        window.app.preset(),
        &before,
        "Back returns to the preset before"
    );
    window.command(Command::Forward);
    assert_eq!(window.app.preset(), &candidate.preset);

    // The batch waits in the lab for the next look.
    window.press(Key::G);
    assert_eq!(window.gallery().mode(), Mode::Lab);
    assert_eq!(window.gallery().shown_candidates().len(), 6);
    window.command(Command::Lab(LabAct::Apply(4)));
    assert_eq!(
        window.app.preset(),
        &window.gallery().shown_candidates()[4].preset,
        "a script applies a candidate by its place"
    );
}

#[test]
fn keeping_a_candidate_writes_a_preset_that_loads_validates_and_is_listed() {
    let mut window = Window::new("keep");
    window.batch(None, 11);
    let candidate = window.gallery().shown_candidates()[2].clone();
    window.command(Command::Lab(LabAct::Keep(2)));
    let path = window.presets_dir.join(format!("{}.toml", candidate.name));
    assert!(path.exists(), "kept as {}", path.display());
    let loaded = presets::load_preset(&path).expect("the kept file loads and validates");
    assert_eq!(loaded, candidate.preset, "the file holds the candidate");
    assert_eq!(
        loaded.description, candidate.preset.description,
        "with its name and description"
    );
    let kept = &window.gallery().shown_candidates()[2];
    assert_eq!(
        kept.kept.as_deref(),
        Some(path.as_path()),
        "the tile is marked kept"
    );
    let painted = window.pass(Vec::new());
    assert!(shows(&painted, "kept"), "the kept mark shows on the tile");

    window.press(Key::L);
    assert_eq!(window.gallery().mode(), Mode::Presets);
    let listed: Vec<String> = window
        .gallery()
        .shown()
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    assert!(
        listed.contains(&candidate.name),
        "the kept preset is among the presets: {listed:?}"
    );

    // Keeping it again writes nothing new.
    window.press(Key::L);
    window.command(Command::Lab(LabAct::Keep(2)));
    let files = presets::discover(&window.presets_dir).expect("listed");
    assert_eq!(
        files.len(),
        3,
        "the shipped two and the one kept: {files:?}"
    );
}

#[test]
fn a_name_clash_takes_the_next_free_name_and_never_overwrites() {
    let mut window = Window::new("clash");
    window.batch(None, 77);
    let candidate = window.gallery().shown_candidates()[0].clone();
    let taken = window.presets_dir.join(format!("{}.toml", candidate.name));
    let other = presets::to_toml(&Preset::new("a520")).expect("serialises");
    std::fs::write(&taken, &other).expect("a different preset under the name");
    window.press(Key::K);
    let second = window
        .presets_dir
        .join(format!("{}-2.toml", candidate.name));
    assert_eq!(
        std::fs::read_to_string(&taken).expect("still there"),
        other,
        "the file of the same name is left alone"
    );
    assert_eq!(
        presets::load_preset(&second).expect("kept under the next name"),
        candidate.preset
    );
    assert_eq!(
        window.gallery().shown_candidates()[0].kept.as_deref(),
        Some(second.as_path())
    );

    // The file helper: the same text again is the same file; a third preset takes -3.
    let dir = scratch("clash-helper");
    let a = presets::keep(&dir, "a520-x", &candidate.preset).expect("kept");
    assert_eq!(a, dir.join("a520-x.toml"));
    assert_eq!(
        presets::keep(&dir, "a520-x", &candidate.preset).expect("kept again"),
        a,
        "a file that holds the preset already is the one kept"
    );
    let mut different = candidate.preset.clone();
    different.seed += 1;
    assert_eq!(
        presets::keep(&dir, "a520-x", &different).expect("kept"),
        dir.join("a520-x-2.toml")
    );
}

#[test]
fn discard_keep_all_and_discard_the_rest_act_on_the_batch() {
    let mut window = Window::new("discard");
    window.batch(None, 900);
    let names = window.names();
    window.command(Command::Lab(LabAct::Discard(1)));
    let mut expected = names.clone();
    expected.remove(1);
    assert_eq!(window.names(), expected, "Discard takes the tile away");

    // Keys: the selection moves on from a discarded tile.
    let selected = window
        .gallery()
        .selected_candidate()
        .map(|candidate| candidate.name.clone());
    assert_eq!(selected.as_deref(), Some(expected[0].as_str()));
    window.press(Key::Delete);
    expected.remove(0);
    assert_eq!(
        window.names(),
        expected,
        "Delete discards the selected tile"
    );
    assert_eq!(
        window
            .gallery()
            .selected_candidate()
            .map(|candidate| candidate.name.clone()),
        Some(expected[0].clone()),
        "the next tile is selected"
    );
    window.press(Key::K);
    assert!(
        window.gallery().shown_candidates()[0].kept.is_some(),
        "K keeps it"
    );

    window.command(Command::Lab(LabAct::DiscardRest));
    assert_eq!(
        window.names(),
        [expected[0].clone()],
        "Discard the rest leaves the kept tile"
    );

    window.command(Command::Lab(LabAct::Roll {
        family: None,
        seed: Some(1200),
    }));
    window.command(Command::Lab(LabAct::KeepAll));
    assert!(
        window
            .gallery()
            .shown_candidates()
            .iter()
            .all(|candidate| candidate.kept.as_ref().is_some_and(|path| path.exists())),
        "Keep all keeps every candidate"
    );
    let files = presets::discover(&window.presets_dir).expect("listed");
    assert_eq!(files.len(), 2 + 1 + 6, "{files:?}");
}

#[test]
fn the_lab_switches_with_l_rolls_with_r_and_filters_as_the_gallery() {
    let mut window = Window::new("keys");
    window.press(Key::G);
    assert_eq!(
        window.gallery().mode(),
        Mode::Presets,
        "the gallery opens on the presets"
    );
    window.press(Key::L);
    assert_eq!(window.gallery().mode(), Mode::Lab);
    assert!(
        window.gallery().candidates().is_empty(),
        "the lab starts empty"
    );
    let painted = window.pass(Vec::new());
    assert!(shows(&painted, "Roll"), "the lab offers Roll");
    window.press(Key::R);
    assert_eq!(window.gallery().candidates().len(), 6, "R rolls a batch");
    let first = window.names();
    window.press(Key::R);
    assert_ne!(window.names(), first, "R rolls anew with a fresh seed");

    // The filter narrows the candidates by name, description or bend section.
    let name = window.names()[3].clone();
    let painted = window.pass(Vec::new());
    let filter = painted
        .iter()
        .find(|shape| shape.visible && shape.text == "Filter by name, description or bend")
        .expect("the filter box shows")
        .rect
        .center();
    let button = |pressed| Event::PointerButton {
        pos: filter,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    window.pass(vec![Event::PointerMoved(filter), button(true)]);
    window.pass(vec![button(false)]);
    window.pass(vec![Event::Text(name.clone())]);
    window.pass(Vec::new());
    assert_eq!(window.names(), [name], "the filter matches the name");
    // While the filter box has the keyboard, L does not switch the grid.
    window.press(Key::L);
    assert_eq!(window.gallery().mode(), Mode::Lab);
}
