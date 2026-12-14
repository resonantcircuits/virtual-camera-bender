//! The bender's hands in the app: the drift panel, and play, scrub and export moving the knobs.
//!
//! The drift panel loads and writes `[drift]` and keeps its values while off; its die
//! rolls the hands alone. A still holds the knobs where the preset puts them; a video
//! frame's render holds them where the core's hands do at the frame's time, the same
//! whether the frame is reached by play or by the scrubber; the video export moves them
//! frame by frame as `vcb render-video` does, to the byte; a new camera on a video takes
//! hands, on a still none, and so do the lab's candidates.
//!
//! The video tests generate their clip with ffmpeg and are skipped, with a note on
//! stderr, when ffmpeg is not installed.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::App as _;
use eframe::egui::{self, Event, Pos2, RawInput, Rect};
use vcb_app::app::{App, Command, Setup};
use vcb_app::export::{Export, Outcome, Quality, Settings, Take};
use vcb_app::gallery::LabAct;
use vcb_app::panels::Panels;
use vcb_app::panels::drift::{self, DriftPanel};
use vcb_app::presets;
use vcb_app::roll::Scope;
use vcb_core::preset::{Drift, RailBend, Resolution};
use vcb_core::random::{self, Band, Ranges};
use vcb_core::{Camera, Frame, Preset, Simulator};
use vcb_io::video::{Codec, ReadOptions, VideoReader, VideoWriter, WriteOptions, frame_to_even};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn camera() -> Camera {
    presets::load_camera(&root().join("cameras"), "a520").expect("the A520 camera file")
}

/// The scratch folder of this test binary, with a subfolder `name` emptied for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("vcb_app_drift")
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

/// A rail bend and a bus bend on a 160-pixel match-input sensor with hands that wander far and fast.
///
/// The rail's load and the bus bend's pot wander; jogs flip the bend's switches now and
/// then, so a frame's look depends on where the hands are.
fn drifting() -> Preset {
    let mut preset = presets::load_preset(&root().join("presets/a520-hpf.toml")).expect("shipped");
    preset.readout.resolution = Resolution::MatchInput;
    // Half the clip's size: frames compare alike at any size and render four times faster.
    preset.readout.long_edge = Some(160);
    preset.bend.rail = Some(RailBend {
        load_ma: 200.0,
        ripple_mv: 40.0,
        ..RailBend::default()
    });
    preset.drift = Some(Drift {
        wander_frac: 0.5,
        speed_hz: 4.0,
        jog_hz: 1.5,
    });
    preset
}

/// Writes `preset` to `dir/name.toml` and returns the file.
fn write(dir: &Path, name: &str, preset: &Preset) -> PathBuf {
    let path = dir.join(format!("{name}.toml"));
    std::fs::write(&path, presets::to_toml(preset).expect("serialises")).expect("written");
    path
}

/// The app and the context it draws into, as the window would hold them.
struct Window {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
    time: f64,
    dir: PathBuf,
}

impl Window {
    /// The app with `source` open.
    fn new(name: &str, source: Option<&Path>) -> Self {
        let dir = scratch(name);
        let source = source.map_or_else(|| photo(&dir), Path::to_path_buf);
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let presets_dir = dir.join("presets");
        std::fs::create_dir_all(&presets_dir).expect("preset folder");
        let app = App::with_setup(
            &cc,
            Setup {
                path: Some(source),
                camera_dir: root().join("cameras"),
                presets_dir,
                screenshot: None,
            },
        );
        let mut window = Self {
            ctx,
            app,
            frame: eframe::Frame::_new_kittest(),
            time: 0.0,
            dir,
        };
        window.until("the source opens", App::has_source);
        window
    }

    /// Applies `preset` as a preset file and waits for its full render.
    fn apply(&mut self, preset: &Preset) {
        let path = write(&self.dir, "drifting", preset);
        self.command(Command::Preset(path));
        self.until("the full render", App::shows_full_render);
    }

    /// Runs one logic and ui pass with `events`.
    fn pass(&mut self, events: Vec<Event>) {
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
    }

    /// Carries out `command`, then runs a pass.
    fn command(&mut self, command: Command) {
        self.app.command(&self.ctx, command);
        self.pass(Vec::new());
    }

    /// Runs passes until `done` holds, failing with `what` after a few minutes.
    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let deadline = Instant::now() + Duration::from_mins(4);
        loop {
            self.pass(Vec::new());
            if done(&self.app) {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting until {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // Hand the uploaded textures to a pass, as a renderer would, before the context goes.
        let mut output = self.ctx.run_ui(RawInput::default(), |_| {});
        output.textures_delta.clear();
    }
}

#[test]
fn the_drift_panel_loads_writes_and_keeps_its_values_while_off() {
    let preset = drifting();
    let panels = Panels::from_preset(&preset);
    assert!(panels.drift.enabled);
    assert_eq!(Some(panels.drift.drift), preset.drift);
    let mut written = Preset::new("a520");
    panels.apply(&mut written);
    assert_eq!(written.drift, preset.drift, "the panel writes [drift] back");

    let mut off = panels.clone();
    off.drift.enabled = false;
    off.apply(&mut written);
    assert_eq!(written.drift, None, "off, the preset has no [drift]");
    assert_eq!(
        Some(off.drift.drift),
        preset.drift,
        "and the panel keeps its values"
    );
    off.load(&Preset::new("a520"));
    assert_eq!(
        Some(off.drift.drift),
        preset.drift,
        "a preset without hands moves the switch only"
    );

    let mut reset = panels;
    let mut target = preset.clone();
    reset.reset_hands(&mut target);
    assert_eq!(target.drift, None);
    assert_eq!(reset.drift, DriftPanel::default());

    // A preset with hands round-trips through the app's writer.
    let text = presets::to_toml(&preset).expect("serialises");
    assert!(text.contains("[drift]"), "{text}");
    assert_eq!(presets::from_toml(&text).expect("reads"), preset);
}

#[test]
fn the_hands_die_rolls_the_drift_alone_and_back_undoes_it() {
    let mut window = Window::new("die", None);
    let preset = Preset {
        drift: None,
        ..drifting()
    };
    window.apply(&preset);
    window.command(Command::Band(Band::Wrecked));
    window.command(Command::Hands(31));
    let rolled = window.app.preset().clone();
    assert_eq!(rolled.drift, Some(random::roll_drift(31, Band::Wrecked)));
    assert_eq!(
        Preset {
            drift: None,
            ..rolled.clone()
        },
        preset,
        "the die rolls the hands and nothing else"
    );
    assert_eq!(
        window.app.current().name,
        "drifting",
        "a roll of the hands keeps the preset's name"
    );
    window.command(Command::Back);
    assert_eq!(window.app.preset(), &preset);
}

#[test]
fn a_still_holds_the_knobs_where_the_preset_puts_them() {
    let mut window = Window::new("still", None);
    let preset = drifting();
    window.apply(&preset);
    let hold = window.app.hold().expect("the preset's hands are reported");
    assert_eq!(hold.time_s, 0.0, "a still is the take's first instant");
    assert_eq!(
        hold.held, hold.set,
        "a still holds every knob at the preset's value"
    );
    let ranges = Ranges::new(&camera());
    assert_eq!(drift::moved(&hold.set, &hold.held, &ranges), Vec::new());

    window.command(Command::Roll(Scope::Camera));
    assert_eq!(
        window.app.preset().drift,
        None,
        "a new camera on a still has no hands"
    );
}

/// The bend sections and the sensor's exposure of `preset`, which drift moves.
///
/// A played frame is a preview, whose readout is the preset's at match-input size, so
/// the readout is left out.
fn knobs(preset: &Preset) -> String {
    format!("{:?} {:?}", preset.bend, preset.sensor)
}

#[test]
fn play_and_the_scrubber_hold_the_knobs_alike_at_each_frame() {
    let Some(clip) = common::clip() else { return };
    let camera = camera();
    let mut window = Window::new("play", Some(clip));
    let preset = drifting();
    window.apply(&preset);
    assert_eq!(window.app.frame_index(), Some(0));
    let first = window.app.hold().expect("the hands hold the knobs").clone();
    assert_eq!(first.held, first.set, "frame 0 is the preset itself");

    // Play from frame 0 to the end, noting where each played frame held the knobs.
    window.command(Command::Play);
    assert!(window.app.is_playing());
    let mut played = BTreeMap::new();
    let deadline = Instant::now() + Duration::from_mins(4);
    while window.app.is_playing() {
        window.pass(Vec::new());
        if let (Some(index), Some(hold)) = (window.app.frame_index(), window.app.hold()) {
            played.insert(index, (hold.time_s, knobs(&hold.held)));
        }
        assert!(Instant::now() < deadline, "play ends");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        played.len() >= 10,
        "play renders frame after frame: {:?}",
        played.keys()
    );
    let fps = 10.0;
    let mut moved = 0;
    for (&index, (time_s, held)) in &played {
        assert!(
            (time_s - index as f64 / fps).abs() < 1e-9,
            "frame {index} is held at its own time, {time_s} s"
        );
        let expected = vcb_core::drift::drifted(&camera, &preset, index as f64 / fps);
        assert_eq!(
            held,
            &knobs(&expected),
            "play holds frame {index}'s knobs where the core's hands do"
        );
        moved += usize::from(*held != knobs(&preset));
    }
    assert!(
        moved >= played.len() / 2,
        "the hands move the knobs during play"
    );

    // A scrub to a played frame holds its knobs as play did, preview and full render alike.
    for index in [3, 11, 19] {
        let Some((_, during_play)) = played.get(&index) else {
            continue;
        };
        window.command(Command::Frame(index));
        window.until("the frame's full render", |app| {
            app.frame_index() == Some(index) && app.awaiting().is_none()
        });
        let hold = window.app.hold().expect("the hands hold the knobs");
        assert!((hold.time_s - index as f64 / fps).abs() < 1e-9);
        assert_eq!(
            &knobs(&hold.held),
            during_play,
            "a scrub to frame {index} holds the knobs where play held them"
        );
        assert_eq!(hold.set, preset, "the panels keep the preset's own values");
    }
}

#[test]
fn a_new_camera_on_a_video_takes_the_hands_and_so_do_the_labs_candidates() {
    let Some(clip) = common::clip() else { return };
    let mut window = Window::new("video-roll", Some(clip));
    let mut preset = Preset::new("a520");
    preset.readout.resolution = Resolution::MatchInput;
    window.apply(&preset);
    window.command(Command::Band(Band::Broken));
    window.command(Command::Roll(Scope::Camera));
    let last = window.app.last_roll().expect("rolled").request;
    assert!(last.hands, "a new camera on a video asks for the hands");
    assert_eq!(
        window.app.preset().drift,
        Some(random::roll_drift(last.seed, Band::Broken)),
        "the hands come from the camera's seed and band"
    );
    // The family buttons and the dice leave the hands as they are.
    let hands = window.app.preset().drift;
    window.command(Command::Roll(Scope::Family(
        vcb_core::random::Family::Power,
    )));
    assert_eq!(window.app.preset().drift, hands);

    window.command(Command::Lab(LabAct::Open));
    window.command(Command::Lab(LabAct::Roll {
        family: None,
        seed: Some(500),
    }));
    for candidate in window.app.gallery().candidates() {
        assert_eq!(
            candidate.preset.drift,
            Some(random::roll_drift(candidate.request.seed, Band::Broken)),
            "a candidate rolled on a video has hands"
        );
    }
}

/// Every frame of the video at `path`, decoded.
fn decoded(path: &Path) -> Vec<Vec<u8>> {
    let mut reader = VideoReader::open(path, ReadOptions::default()).expect("reader");
    std::iter::from_fn(|| reader.next_frame().expect("decodes"))
        .map(|scene| scene.to_srgb8())
        .collect()
}

/// Renders the clip as `vcb render-video` does, writing it to `output`: the knobs moved to `index / fps` before each frame.
fn render_video(camera: &Camera, preset: &Preset, input: &Path, output: &Path) -> Vec<Vec<u8>> {
    let mut reader = VideoReader::open(input, ReadOptions::default()).expect("reader");
    let mut simulator = Simulator::builder((camera.clone(), preset.clone()))
        .input_size(reader.width(), reader.height())
        .build()
        .expect("builds");
    let timing = simulator.timing();
    let (width, height) = (timing.output_width & !1, timing.output_height & !1);
    let crop = (width, height) != (timing.output_width, timing.output_height);
    let fps = reader.info().fps;
    let options = WriteOptions {
        fps,
        crf: Quality::Small.crf(),
        codec: Codec::H264,
    };
    let mut writer = VideoWriter::create(output, width, height, options).expect("writer");
    let mut frames = Vec::new();
    let mut index = 0;
    while let Some(scene) = reader.next_frame().expect("decodes") {
        simulator
            .drift_to(index as f64 / fps)
            .expect("the knobs move");
        let frame = simulator.frame(&scene, index);
        frames.push(frame.rgb().to_vec());
        if crop {
            writer.write_frame(&frame_to_even(frame)).expect("written");
        } else {
            writer.write_frame(frame).expect("written");
        }
        index += 1;
    }
    writer.finish().expect("finished");
    frames
}

/// Exports the clip through the app's export job and waits for it.
fn export(camera: &Camera, preset: &Preset, input: &Path, output: PathBuf) {
    let settings = Settings {
        input: input.to_path_buf(),
        output,
        camera: camera.clone(),
        preset: preset.clone(),
        codec: Codec::H264,
        quality: Quality::Small,
        start_s: 0.0,
        duration_s: None,
    };
    let job = Export::start(settings, || {}).expect("thread starts");
    let deadline = Instant::now() + Duration::from_mins(3);
    loop {
        if let Some(result) = job.poll() {
            let outcome = result.expect("the export succeeds");
            assert!(
                matches!(outcome, Outcome::Finished { frames: 20, .. }),
                "{outcome:?}"
            );
            return;
        }
        assert!(Instant::now() < deadline, "the export ends");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_export_moves_the_knobs_as_render_video_does() {
    let Some(clip) = common::clip() else { return };
    let camera = camera();
    let preset = drifting();
    let dir = scratch("export");

    // Frame by frame, the export's take renders what render-video's loop renders.
    let reference_path = dir.join("render-video.mp4");
    let reference = render_video(&camera, &preset, clip, &reference_path);
    let mut reader = VideoReader::open(clip, ReadOptions::default()).expect("reader");
    let mut take = Take::new(
        &camera,
        &preset,
        [reader.width(), reader.height()],
        reader.info().fps,
    )
    .expect("the take starts");
    let mut index = 0;
    while let Some(scene) = reader.next_frame().expect("decodes") {
        assert_eq!(
            take.frame(&scene).expect("renders").rgb(),
            reference[index].as_slice(),
            "frame {index} of the take is render-video's"
        );
        index += 1;
    }
    assert_eq!(index, 20);

    // And the file the export writes holds the frames render-video's file holds. Both
    // files are encoded here, by the same ffmpeg with the same settings, and x264 gives
    // the same stream for the same frames unless asked not to (`--non-deterministic`),
    // so the comparison holds on any machine without a stored reference.
    let exported_path = dir.join("export.mp4");
    export(&camera, &preset, clip, exported_path.clone());
    let exported = decoded(&exported_path);
    assert_eq!(exported.len(), 20);
    assert!(
        exported == decoded(&reference_path),
        "the exported video decodes to render-video's frames"
    );

    // The hands change the video: without them the clip renders other frames, from the
    // first frame on, which is the preset itself either way.
    let still = Preset {
        drift: None,
        ..preset.clone()
    };
    let plain = render_video(&camera, &still, clip, &dir.join("plain.mp4"));
    assert_eq!(
        plain[0], reference[0],
        "frame 0 is the preset itself either way"
    );
    let differ = plain.iter().zip(&reference).filter(|(a, b)| a != b).count();
    assert!(
        differ >= 10,
        "the hands move most frames: {differ} of 20 differ"
    );
    let plain_path = dir.join("plain-export.mp4");
    export(&camera, &still, clip, plain_path.clone());
    assert!(
        decoded(&plain_path) != exported,
        "an export without the hands writes another video"
    );
}

#[test]
fn the_moved_list_names_each_value_with_its_unit() {
    let ranges = Ranges::new(&camera());
    let set = drifting();
    let mut held = set.clone();
    if let Some(rail) = &mut held.bend.rail {
        rail.load_ma = 231.0;
    }
    if let Some(bus) = &mut held.bend.bus {
        bus.function = vcb_core::bus::Function::Divide;
    }
    let moved = drift::moved(&set, &held, &ranges);
    let rows: Vec<(String, String, String)> = moved
        .into_iter()
        .map(|row| (row.field, row.set, row.held))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "bus.function".to_owned(),
                "bypass".to_owned(),
                "divide".to_owned()
            ),
            (
                "rail.load_ma".to_owned(),
                "200 mA".to_owned(),
                "231 mA".to_owned()
            ),
        ]
    );
    assert_eq!(
        drift::summary(&Drift {
            wander_frac: 0.1,
            speed_hz: 0.5,
            jog_hz: 0.05,
        }),
        "The knobs wander 10 % of their span, a new heading every 2 s; a jog every 20 s on average."
    );
}
