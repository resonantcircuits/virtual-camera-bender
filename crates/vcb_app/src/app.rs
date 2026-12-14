//! The application state and the window layout.
//!
//! The window has a top bar (files, presets, camera, view), the Randomize bar under
//! it, the viewport in the centre, the inspector on the right with the signal-path
//! strip above the panels, a transport bar for videos and a status line at the
//! bottom. [`App`] owns the source,
//! the camera, the preset under edit and the frame on screen, and turns every change
//! of the preset into render jobs: a preview at once, and the full render when the
//! drag ends or the preset has been still for [`SETTLE`]. For a video it also owns the
//! decoder and the frame cache, plays the clip through the preview simulator one frame
//! after the other, and runs video exports in the background. The preset gallery
//! (G) covers the viewport while it is open; the app feeds its thumbnail requests to
//! the render worker, behind the renders, and applies the preset picked in it as the
//! preset picker does.
//!
//! Rolls come from the Randomize bar (a new camera, a family, the band, the seed), from
//! the dice of the blocks and of the drift panel, and from the gallery's lab, whose
//! candidates are rolls made ahead; [`crate::roll`] makes the preset, which the app
//! applies as it applies a picked one, keeping the preset it replaces for Back. While a
//! video is loaded a new camera takes the bender's hands too. Presets picked, loaded
//! and reset go through the same history. [`App::command`] asks for the same things
//! from outside the window, for the offscreen screenshots and the tests.
//!
//! Every render of a video frame carries the frame's time, so the render worker moves
//! the knobs to where the preset's `[drift]` holds them then: play, the scrubber and a
//! paused frame's previews show the knobs as `vcb render-video` moves them, and the
//! video export moves them frame by frame as it does. The drift panel lists what the
//! hands moved for the frame on screen.
//!
//! Replies from the worker threads are taken in by `App::logic`, which eframe runs
//! before every ui pass and also while the window is hidden and no ui pass runs, so a
//! render that finishes behind other windows is shown once the window comes back.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, CentralPanel, ComboBox, CornerRadius, Layout, Margin, Panel, ProgressBar,
    RichText, ScrollArea, Slider, Ui, Vec2, ViewportCommand,
};
use vcb_core::random::{Band, Family, Ranges};
use vcb_core::{Camera, Frame, Preset, Timing};

use crate::export::{self, Choice, Dialog, Export, Outcome};
use crate::gallery::{Gallery, LabAct, Mode, Pick};
use crate::io::{self, Source, Task};
use crate::panels::drift::{Moved, Take};
use crate::panels::{self, Ask, Bench, Block, Drawn, Edit, PanelId, Panels, Target};
use crate::presets::{self, Current, Entry};
use crate::render::{
    self, Answer, Generations, Hold, Job, Renderer, Reply, Request as Render, Worker,
};
use crate::roll::{self, History, Last, Request, Scope, Step, band_title, family_title};
use crate::shortcuts::{self, Action};
use crate::theme;
use crate::video::{self, Clip, Decoded, FrameCache, Next, PlayStream, VideoFrame};
use crate::viewport::{self, Picture, Texture, View};

/// How long the preset must stay unchanged, outside a drag, before the full render.
pub const SETTLE: Duration = Duration::from_millis(150);

/// Width the toolbar keeps for its view buttons, Fit and 1:1, on the right, in points.
const VIEW_BUTTONS: f32 = theme::GRID * 12.0;

/// Narrowest the toolbar's description of the preset may be before it is left out, in points.
const DESCRIPTION_MIN: f32 = theme::GRID * 6.0;

/// Window width below which the toolbar leaves out the pickers' "Camera" and "Preset" labels, in points.
///
/// At the window's narrowest, 1000 points, the buttons, the pickers and Gallery with
/// their labels leave no room for Fit and 1:1; without the labels they fit, and the
/// pickers' hover texts name them.
const LABELLED_TOOLBAR: f32 = theme::GRID * 140.0;

/// Width of the inspector when the window opens, in points.
const INSPECTOR_WIDTH: f32 = 408.0;

/// Environment variable naming a PNG file: after the first full render the app saves
/// the window to it and quits, for checking the layout without a person at the screen.
pub const SCREENSHOT_ENV: &str = "VCB_APP_SCREENSHOT";

/// Frames over which the play-through rate is averaged.
const RATE_WINDOW: usize = 16;

/// How often the status line refreshes while a video export runs.
const EXPORT_REFRESH: Duration = Duration::from_millis(250);

/// How long the status line says "circuit reset" after rewiring reset the bus bend.
///
/// Long enough to be read after letting go of a switch, short enough not to linger.
const CIRCUIT_RESET_NOTICE: Duration = Duration::from_secs(2);

/// The frame on screen and how it was made.
#[derive(Debug, Clone)]
struct Shown {
    generation: u64,
    preview: bool,
    frame: Arc<Frame>,
    sensor: [u32; 2],
    elapsed: Duration,
    /// Where the preset's hands held the knobs, if its `[drift]` moves anything.
    hold: Option<Hold>,
    /// The values the hands moved for the frame, for the drift panel.
    moved: Vec<Moved>,
}

/// The source file and its texture.
#[derive(Debug)]
struct Loaded {
    source: Source,
    original: Texture,
}

/// A line for the status bar.
#[derive(Debug, Clone, Default)]
struct Message {
    text: String,
    error: bool,
}

impl Message {
    fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }

    fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }
}

/// A video in front of the lens: the clip, the frame chosen, and what reads frames.
#[derive(Debug)]
struct Video {
    clip: Clip,
    /// The frame the user has chosen, or the last one played.
    index: u64,
    /// The frame whose full-size scene the source holds.
    loaded: u64,
    decoder: Option<Worker<u64, Decoded>>,
    cache: FrameCache<VideoFrame>,
    play: Option<Play>,
}

/// Play-through: frames streamed at preview size and rendered one after the other.
#[derive(Debug)]
struct Play {
    stream: PlayStream,
    /// The generation and frame index of the render in flight.
    in_flight: Option<(u64, u64)>,
    /// When the most recent frames came back from the renderer.
    times: VecDeque<Instant>,
}

impl Play {
    /// Frames shown per second over the last few frames.
    fn rate(&self) -> Option<f64> {
        let (first, last) = (self.times.front()?, self.times.back()?);
        let span = last.duration_since(*first).as_secs_f64();
        (self.times.len() > 1 && span > 0.0).then(|| (self.times.len() - 1) as f64 / span)
    }
}

/// What the transport bar asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transport {
    Step(i64),
    TogglePlay,
    Seek(u64),
}

/// The desktop app: state, render scheduling and layout.
#[derive(Debug)]
pub struct App {
    camera_dir: PathBuf,
    presets_dir: PathBuf,
    cameras: Vec<Entry>,
    presets: Vec<Entry>,
    gallery: Gallery,
    camera: Option<Arc<Camera>>,
    /// The camera's range table, which every knob and every roll reads.
    ranges: Option<Arc<Ranges>>,
    /// The severity band of the next roll.
    band: Band,
    /// The knobs the panels drew in the last pass, with their table keys.
    knobs: Vec<Drawn>,
    /// The presets before the last rolls, resets and preset changes.
    history: History,
    /// The last roll, to repeat it with another seed.
    last_roll: Option<Last>,
    /// The seed the Randomize bar shows: the last roll's, or one typed in.
    roll_seed: u64,
    preset: Preset,
    current: Current,
    panels: Panels,
    timing: Option<Timing>,
    loaded: Option<Loaded>,
    video: Option<Video>,
    shown: Option<Shown>,
    texture: Option<Texture>,
    worker: Option<Worker<Render, Answer>>,
    generations: Generations,
    latest_full: bool,
    settle: Option<Instant>,
    /// A render waiting for the chosen video frame: whether it is a preview.
    waiting: Option<bool>,
    power_cycle: u64,
    /// Frames the full render's simulator has run since power-on.
    running: Option<u64>,
    export: Option<PathBuf>,
    opening: Option<Task<Source>>,
    writing: Option<Task<PathBuf>>,
    dialog: Option<Dialog>,
    exporting: Option<Export>,
    scroll_to: Option<Target>,
    view: View,
    view_rect: egui::Rect,
    message: Message,
    render_error: Option<String>,
    screenshot: Option<PathBuf>,
    title: String,
    /// Whether a control was being dragged in the last ui pass.
    dragging: bool,
    /// When a render last reported that rewiring returned the bus bend to power-on.
    circuit_reset: Option<Instant>,
}

/// Something asked of the app from outside its window, as a person would ask it there.
///
/// For scripted runs: the offscreen screenshots ([`crate::offscreen`]) and the tests.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Applies the preset file as the preset picker applies a shipped preset.
    Preset(PathBuf),
    /// Scrolls the inspector to a panel or a block.
    Reveal(Target),
    /// Opens the gallery, or closes it.
    Gallery,
    /// Sets the severity band of the next rolls.
    Band(Band),
    /// Rolls with a fresh seed, as the Randomize bar and the dice do.
    Roll(Scope),
    /// Repeats the last roll with a seed, as the bar's seed field does.
    Reroll(u64),
    /// Switches a block off and returns it to its fresh values, as its reset does.
    Reset(Block),
    /// Returns to the preset before the last roll, reset or preset change.
    Back,
    /// Returns to the preset "Back" left.
    Forward,
    /// Does something in the gallery's lab: opens it, rolls a batch, applies, keeps or discards.
    Lab(LabAct),
    /// Chooses a frame of the video and renders it, as the scrubber does.
    Frame(u64),
    /// Starts or stops playing the video, as the play button does.
    Play,
    /// Rolls the bender's hands with this seed at the current band, as the drift panel's die does.
    Hands(u64),
}

/// What the app starts with: the first file, the camera and preset folders, the screenshot switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    /// The image or video to open first.
    pub path: Option<PathBuf>,
    /// The folder of camera files.
    pub camera_dir: PathBuf,
    /// The folder of the preset list and the gallery.
    pub presets_dir: PathBuf,
    /// Where to save the window after the first full render, before quitting.
    pub screenshot: Option<PathBuf>,
}

impl Setup {
    /// The setup the environment asks for: [`presets::camera_dir`],
    /// [`presets::presets_dir`] and [`SCREENSHOT_ENV`].
    #[must_use]
    pub fn from_env(path: Option<PathBuf>) -> Self {
        Self {
            path,
            camera_dir: presets::camera_dir(),
            presets_dir: presets::presets_dir(),
            screenshot: std::env::var_os(SCREENSHOT_ENV).map(PathBuf::from),
        }
    }
}

impl App {
    /// Sets up the theme, the render worker and the camera, then opens `path` if given.
    ///
    /// The camera folder and the screenshot switch come from the environment.
    #[must_use]
    pub fn new(cc: &eframe::CreationContext<'_>, path: Option<PathBuf>) -> Self {
        Self::with_setup(cc, Setup::from_env(path))
    }

    /// Sets up the theme, the render worker and the camera as `setup` says, then opens its file.
    #[must_use]
    pub fn with_setup(cc: &eframe::CreationContext<'_>, setup: Setup) -> Self {
        let Setup {
            path,
            camera_dir,
            presets_dir,
            screenshot,
        } = setup;
        let ctx = cc.egui_ctx.clone();
        theme::apply(&ctx);
        let waker = ctx.clone();
        let mut renderer = Renderer::default();
        let worker = Worker::spawn_lanes(
            "vcb-render",
            Render::lane,
            move |request: Render| renderer.answer(&request),
            move || waker.request_repaint(),
        );
        let mut app = Self {
            cameras: Vec::new(),
            presets: presets::discover(&presets_dir).unwrap_or_default(),
            gallery: Gallery::default(),
            presets_dir,
            camera: None,
            ranges: None,
            band: Band::default(),
            knobs: Vec::new(),
            history: History::default(),
            last_roll: None,
            roll_seed: 1,
            preset: Preset::new(""),
            current: Current::unsaved("untitled", &Preset::new("")),
            panels: Panels::default(),
            timing: None,
            loaded: None,
            video: None,
            shown: None,
            texture: None,
            worker: None,
            generations: Generations::default(),
            latest_full: false,
            settle: None,
            waiting: None,
            power_cycle: 0,
            running: None,
            export: None,
            opening: None,
            writing: None,
            dialog: None,
            exporting: None,
            scroll_to: None,
            view: View::default(),
            view_rect: egui::Rect::NOTHING,
            message: Message::default(),
            render_error: None,
            screenshot,
            title: String::new(),
            dragging: false,
            circuit_reset: None,
            camera_dir,
        };
        match worker {
            Ok(worker) => app.worker = Some(worker),
            Err(error) => {
                app.message = Message::error(format!("cannot start the renderer: {error}"));
            }
        }
        app.start_camera();
        if let Some(path) = path {
            app.open(&ctx, path);
        }
        app
    }

    /// Discovers the cameras and starts with the A520, or the first one, and a clean preset.
    fn start_camera(&mut self) {
        match presets::discover(&self.camera_dir) {
            Ok(cameras) if !cameras.is_empty() => self.cameras = cameras,
            Ok(_) | Err(_) => {
                self.message = Message::error(format!(
                    "no camera files in {}; run from the repository or set {}",
                    self.camera_dir.display(),
                    presets::CAMERAS_ENV
                ));
                return;
            }
        }
        let name = self
            .cameras
            .iter()
            .find(|entry| entry.name == "a520")
            .unwrap_or(&self.cameras[0])
            .name
            .clone();
        match presets::load_camera(&self.camera_dir, &name) {
            Ok(camera) => {
                let mut preset = Preset::new(name);
                preset.seed = 1;
                self.set_camera(camera);
                self.current = Current::unsaved("untitled", &preset);
                self.panels = Panels::from_preset(&preset);
                self.preset = preset;
            }
            Err(error) => self.message = Message::error(format!("{error:#}")),
        }
    }

    /// Makes `camera` the one in use, with its range table.
    fn set_camera(&mut self, camera: Camera) {
        self.ranges = Some(Arc::new(Ranges::new(&camera)));
        self.camera = Some(Arc::new(camera));
    }

    /// The knobs the panels drew in the last pass, each with the key of its field in the range table.
    #[must_use]
    pub fn knobs(&self) -> &[Drawn] {
        &self.knobs
    }

    /// Starts opening `path` in the background.
    fn open(&mut self, ctx: &egui::Context, path: PathBuf) {
        let name = path.display().to_string();
        match Task::spawn(ctx, move || io::open(&path)) {
            Ok(task) => {
                self.opening = Some(task);
                self.message = Message::info(format!("Opening {name}…"));
            }
            Err(error) => self.message = Message::error(format!("cannot open {name}: {error}")),
        }
    }

    /// Takes in finished file operations, render replies, decoded frames and export news.
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.opening.as_ref().and_then(Task::poll) {
            self.opening = None;
            match result {
                Ok(source) => self.install(ctx, source),
                Err(error) => self.message = Message::error(format!("{error:#}")),
            }
        }
        if let Some(result) = self.writing.as_ref().and_then(Task::poll) {
            self.writing = None;
            self.message = match result {
                Ok(path) => Message::info(format!("Exported {}", path.display())),
                Err(error) => Message::error(format!("{error:#}")),
            };
        }
        while let Some(answer) = self.worker.as_ref().and_then(Worker::poll) {
            match answer {
                Answer::Render(reply) => self.receive(ctx, reply),
                Answer::Thumbnail(reply) => {
                    self.gallery.receive(ctx, reply);
                }
            }
        }
        self.poll_frames();
        if let Some(result) = self.exporting.as_ref().and_then(Export::poll) {
            self.exporting = None;
            self.message = match result {
                Ok(Outcome::Finished { path, frames, size }) => Message::info(format!(
                    "Exported {frames} frames of {} × {} px to {}",
                    size[0],
                    size[1],
                    path.display()
                )),
                Ok(Outcome::Cancelled) => Message::info("Video export cancelled"),
                Err(error) => Message::error(format!("video export failed: {error:#}")),
            };
        }
    }

    /// Takes in frames from the decoder; the chosen frame is put in front of the lens.
    fn poll_frames(&mut self) {
        let Some(video) = &mut self.video else {
            return;
        };
        let mut arrived = None;
        let mut failed = None;
        while let Some(decoded) = video.decoder.as_ref().and_then(Worker::poll) {
            match decoded.frame {
                Ok(frame) => {
                    if decoded.index == video.index {
                        arrived = Some(frame.clone());
                    }
                    video.cache.insert(decoded.index, frame);
                }
                Err(message) if decoded.index == video.index => failed = Some(message),
                Err(_) => {}
            }
        }
        let playing = video.play.is_some();
        let index = video.index;
        if let Some(message) = failed {
            self.waiting = None;
            self.message = Message::error(message);
        }
        if let Some(frame) = arrived
            && !playing
        {
            self.use_frame(index, frame);
            if let Some(preview) = self.waiting.take() {
                self.request(preview);
            }
        }
    }

    /// Makes a freshly opened source the working scene.
    fn install(&mut self, ctx: &egui::Context, mut source: Source) {
        let image = std::mem::take(&mut source.original);
        self.waiting = None;
        self.video = None;
        if let Some(clip) = source.clip.take() {
            let waker = ctx.clone();
            let decoder = match video::decoder(&clip, move || waker.request_repaint()) {
                Ok(decoder) => Some(decoder),
                Err(error) => {
                    self.message =
                        Message::error(format!("cannot start the video decoder: {error}"));
                    None
                }
            };
            let mut cache =
                FrameCache::new(video::cache_capacity(clip.info.width, clip.info.height));
            cache.insert(
                0,
                VideoFrame {
                    scene: Arc::clone(&source.scene),
                    original: image.clone(),
                },
            );
            self.video = Some(Video {
                clip,
                index: 0,
                loaded: 0,
                decoder,
                cache,
                play: None,
            });
        }
        let original = Texture::upload(ctx, "original", image);
        if self.camera.is_some() {
            self.message = Message::default();
        }
        self.loaded = Some(Loaded { source, original });
        self.gallery.scene_changed();
        self.generations.invalidate();
        self.shown = None;
        self.view.fit();
        self.refresh_timing();
        self.request(true);
    }

    /// Handles one reply of the render worker.
    fn receive(&mut self, ctx: &egui::Context, reply: Reply) {
        let played = self
            .video
            .as_mut()
            .and_then(|video| {
                let play = video.play.as_mut()?;
                let (generation, index) = play.in_flight?;
                (generation == reply.generation).then(|| {
                    play.in_flight = None;
                    play.times.push_back(Instant::now());
                    if play.times.len() > RATE_WINDOW {
                        play.times.pop_front();
                    }
                    video.index = index;
                    index
                })
            })
            .is_some();
        // Even a stale reply reports a reset its simulator went through.
        if let Ok(output) = &reply.outcome
            && output.reconfigured.buffers_kept()
            && output.reconfigured.bus_reset()
        {
            self.circuit_reset = Some(Instant::now());
            ctx.request_repaint_after(CIRCUIT_RESET_NOTICE);
        }
        if !self.generations.accept(reply.generation) {
            return;
        }
        let latest = self.generations.is_latest(reply.generation);
        match reply.outcome {
            Ok(output) => {
                self.render_error = None;
                match &mut self.texture {
                    Some(texture) => texture.set(output.image),
                    None => self.texture = Some(Texture::upload(ctx, "render", output.image)),
                }
                if !reply.preview {
                    self.running = Some(output.index + 1);
                }
                let moved = match (&output.hold, &self.ranges) {
                    (Some(hold), Some(ranges)) => {
                        panels::drift::moved(&hold.set, &hold.held, ranges)
                    }
                    _ => Vec::new(),
                };
                self.shown = Some(Shown {
                    generation: reply.generation,
                    preview: reply.preview,
                    frame: output.frame,
                    sensor: output.sensor,
                    elapsed: output.elapsed,
                    hold: output.hold,
                    moved,
                });
                if latest && !reply.preview {
                    self.write_pending(ctx);
                    if let Some(path) = self.screenshot.take() {
                        save_screenshot(ctx, path);
                    }
                }
            }
            Err(message) => {
                if latest && self.export.take().is_some() {
                    self.message = Message::error("export cancelled: the full render failed");
                }
                if played {
                    self.stop_play();
                }
                self.render_error = Some(message);
            }
        }
    }

    /// Re-derives the readout timing for the current preset and scene.
    fn refresh_timing(&mut self) {
        self.timing = match (&self.camera, &self.loaded) {
            (Some(camera), Some(loaded)) => Timing::derive(
                camera,
                &self.preset,
                loaded.source.scene.width(),
                loaded.source.scene.height(),
            )
            .ok(),
            _ => None,
        };
    }

    /// Queues a render of the current preset: a preview if one would differ from the full.
    ///
    /// While a video plays, play drives the renders. While the chosen video frame is
    /// still being decoded, the request waits for it.
    fn request(&mut self, preview: bool) {
        if let Some(video) = &self.video {
            if video.play.is_some() {
                return;
            }
            if video.loaded != video.index {
                self.waiting = Some(preview);
                return;
            }
        }
        let (Some(camera), Some(loaded), Some(worker)) = (&self.camera, &self.loaded, &self.worker)
        else {
            return;
        };
        let scene = Arc::clone(&loaded.source.scene);
        let preview = preview && render::needs_preview(&self.preset, &scene);
        let generation = self.generations.issue();
        let job = Job {
            generation,
            scene,
            camera: Arc::clone(camera),
            preset: self.preset.clone(),
            preview,
            power_cycle: self.power_cycle,
            time_s: self.frame_time(),
        };
        if !worker.submit(Render::Render(job)) {
            self.message = Message::error("the renderer stopped; restart the app");
        }
        self.latest_full = !preview;
        self.settle = preview.then(Instant::now);
    }

    /// Requests the full render once the preset has settled.
    fn settle(&mut self, ctx: &egui::Context, dragging: bool) {
        let Some(changed) = self.settle else {
            return;
        };
        let waited = changed.elapsed();
        if dragging {
            return;
        }
        if waited >= SETTLE {
            self.request(false);
        } else {
            ctx.request_repaint_after(SETTLE.saturating_sub(waited));
        }
    }

    /// The chosen video frame's time into the clip in seconds, where the hands hold the knobs; 0 for a still.
    fn frame_time(&self) -> f64 {
        self.video
            .as_ref()
            .map_or(0.0, |video| video.clip.time_s(video.index))
    }

    /// The chosen video frame, or the last one played; `None` for a still.
    #[must_use]
    pub fn frame_index(&self) -> Option<u64> {
        self.video.as_ref().map(|video| video.index)
    }

    /// Whether a video is playing.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.video
            .as_ref()
            .is_some_and(|video| video.play.is_some())
    }

    /// Where the preset's hands held the knobs for the frame on screen, if its `[drift]` moves anything.
    #[must_use]
    pub fn hold(&self) -> Option<&Hold> {
        self.shown.as_ref().and_then(|shown| shown.hold.as_ref())
    }

    /// Whether the frame on screen is the full render of the current preset, and of the chosen video frame.
    #[must_use]
    pub fn shows_full_render(&self) -> bool {
        self.full_on_screen().is_some()
    }

    /// Carries out `command` as the window's controls would.
    pub fn command(&mut self, ctx: &egui::Context, command: Command) {
        let before = self.preset.clone();
        match command {
            Command::Preset(path) => {
                let entry = Entry {
                    name: stem(&path),
                    path,
                };
                self.pick_shipped_preset(&entry);
            }
            Command::Reveal(target) => {
                self.scroll_to = Some(target);
                ctx.request_repaint();
            }
            Command::Gallery => self.toggle_gallery(ctx),
            Command::Band(band) => self.band = band,
            Command::Roll(scope) => self.roll(scope),
            Command::Reroll(seed) => self.reroll(seed),
            Command::Reset(block) => self.reset_block(block),
            Command::Back => self.back(),
            Command::Forward => self.forward(),
            Command::Lab(act) => self.lab(ctx, act),
            Command::Frame(index) => {
                self.stop_play();
                self.choose_frame(index);
            }
            Command::Play => self.toggle_play(ctx),
            Command::Hands(seed) => {
                let request = Request {
                    scope: Scope::Hands,
                    band: self.band,
                    seed,
                    hands: false,
                };
                self.roll_from(request, self.snapshot());
            }
        }
        if self.preset != before {
            self.refresh_timing();
            self.request(true);
        }
    }

    /// Whether an image or a video is in front of the lens.
    #[must_use]
    pub fn has_source(&self) -> bool {
        self.loaded.is_some()
    }

    /// What the app still waits for before the window shows its finished state, if anything.
    ///
    /// A file being opened or written, a video frame being decoded, a render in flight
    /// or not yet asked for, the gallery's thumbnails; `None` once the full render of
    /// the current preset is on screen and the gallery, if open, is complete. Without an
    /// image or a camera nothing renders, and nothing is awaited.
    #[must_use]
    pub fn awaiting(&self) -> Option<&'static str> {
        if self.opening.is_some() {
            return Some("the file to open");
        }
        if self.writing.is_some() {
            return Some("the export to be written");
        }
        if self.waiting.is_some() {
            return Some("the video frame to be decoded");
        }
        if self.gallery.is_open() && self.gallery.is_busy() {
            return Some("the gallery's thumbnails");
        }
        let renders = self.loaded.is_some() && self.camera.is_some() && self.render_error.is_none();
        if renders && !self.shows_full_render() {
            return Some("the full render");
        }
        None
    }

    /// The frame on screen if it is the full render of the current preset and scene.
    ///
    /// While a newly chosen video frame is decoded, the render on screen is still the
    /// last frame's, so it is not the full render of the chosen one.
    fn full_on_screen(&self) -> Option<&Shown> {
        let chosen = self
            .video
            .as_ref()
            .is_none_or(|video| video.loaded == video.index);
        self.shown.as_ref().filter(|shown| {
            chosen
                && !shown.preview
                && self.generations.is_latest(shown.generation)
                && self.settle.is_none()
        })
    }

    /// Exports the full render to `path`, rendering it first if only a preview is shown.
    fn export_to(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.stop_play();
        self.export = Some(path);
        if self.full_on_screen().is_some() {
            self.write_pending(ctx);
        } else {
            self.message = Message::info("Rendering the full frame for export…");
            if !(self.latest_full && self.generations.is_pending()) {
                self.request(false);
            }
        }
    }

    /// Asks where to export the full render as an image, then exports it.
    fn ask_export_image(&mut self, ctx: &egui::Context) {
        if self.loaded.is_none() || self.camera.is_none() {
            return;
        }
        let source = self
            .loaded
            .as_ref()
            .map_or_else(|| "render".to_owned(), |loaded| stem(&loaded.source.path));
        let frame = self
            .video
            .as_ref()
            .map(|video| format!("-{:05}", video.index + 1))
            .unwrap_or_default();
        let name = format!("{source}{frame}-{}.png", self.current.name);
        if let Some(path) = io::pick_export(&name) {
            self.export_to(ctx, path);
        }
    }

    /// Writes the pending export from the full render on screen.
    fn write_pending(&mut self, ctx: &egui::Context) {
        let Some(frame) = self.full_on_screen().map(|shown| Arc::clone(&shown.frame)) else {
            return;
        };
        let Some(path) = self.export.take() else {
            return;
        };
        let task = Task::spawn(ctx, move || io::export(&path, &frame).map(|()| path));
        match task {
            Ok(task) => {
                self.writing = Some(task);
                self.message = Message::info("Exporting…");
            }
            Err(error) => self.message = Message::error(format!("cannot export: {error}")),
        }
    }

    /// Switches to the camera called `name`.
    fn select_camera(&mut self, name: &str) {
        match presets::load_camera(&self.camera_dir, name) {
            Ok(camera) => {
                self.set_camera(camera);
                name.clone_into(&mut self.preset.camera);
            }
            Err(error) => self.message = Message::error(format!("{error:#}")),
        }
    }

    /// Makes `preset` the one under edit, loading its camera; errors keep the old state.
    fn adopt(&mut self, preset: Preset, current: Current) {
        let same_camera = self
            .camera
            .as_ref()
            .is_some_and(|camera| camera.info.name == preset.camera);
        if !same_camera {
            match presets::load_camera(&self.camera_dir, &preset.camera) {
                Ok(camera) => self.set_camera(camera),
                Err(error) => {
                    self.message = Message::error(format!("{error:#}"));
                    return;
                }
            }
        }
        if preset != self.preset {
            self.history.push(self.snapshot());
        }
        self.panels.load(&preset);
        self.preset = preset;
        self.current = current;
        self.message = Message::default();
    }

    /// The preset under edit with its name and saved state, as a step of the history.
    fn snapshot(&self) -> Step {
        Step {
            preset: self.preset.clone(),
            current: self.current.clone(),
        }
    }

    /// Makes `step` the preset under edit, without recording a step of the history.
    fn restore(&mut self, step: Step) {
        let Step { preset, current } = step;
        self.panels.load(&preset);
        self.preset = preset;
        self.current = current;
    }

    /// Rolls `scope` at the current band with a fresh seed, from the preset under edit.
    pub fn roll(&mut self, scope: Scope) {
        let previous = self.last_roll.as_ref().map_or(0, |last| last.request.seed);
        let request = Request {
            scope,
            band: self.band,
            seed: roll::fresh_seed(previous),
            hands: self.video.is_some(),
        };
        self.roll_from(request, self.snapshot());
    }

    /// Repeats the last roll with `seed` from the preset it started from; without one, rolls a new camera.
    pub fn reroll(&mut self, seed: u64) {
        if let Some(Last { request, from }) = self.last_roll.clone() {
            self.roll_from(request.with_seed(seed), from);
        } else {
            let request = Request {
                scope: Scope::Camera,
                band: self.band,
                seed,
                hands: self.video.is_some(),
            };
            self.roll_from(request, self.snapshot());
        }
    }

    /// Rolls as `request` asks from `from` and makes the result the preset under edit.
    ///
    /// The preset it replaces goes into the history. A new camera is named after its
    /// roll and counts as unsaved; a family's or a block's roll keeps `from`'s name.
    fn roll_from(&mut self, request: Request, from: Step) {
        let Some(camera) = self.camera.clone() else {
            return;
        };
        let rolled = roll::roll(&from.preset, &camera, &request);
        let current = if request.is_camera() {
            Current::rolled(roll::stem(&rolled, request.seed))
        } else {
            from.current.clone()
        };
        self.history.push(self.snapshot());
        self.restore(Step {
            preset: rolled,
            current,
        });
        self.roll_seed = request.seed;
        self.message = Message::info(request.summary());
        self.last_roll = Some(Last { request, from });
    }

    /// Switches `block` off and returns it to the panel's fresh values.
    fn reset_block(&mut self, block: Block) {
        let mut preset = self.preset.clone();
        self.panels.reset(block, &mut preset);
        if preset != self.preset {
            self.history.push(self.snapshot());
            self.preset = preset;
        }
    }

    /// Takes the hands off the knobs and returns the drift panel to its fresh values.
    fn reset_hands(&mut self) {
        let mut preset = self.preset.clone();
        self.panels.reset_hands(&mut preset);
        if preset != self.preset {
            self.history.push(self.snapshot());
            self.preset = preset;
        }
    }

    /// Carries out `act` in the gallery's lab, as its controls and keys do.
    ///
    /// A roll replaces the batch with candidates rolled from the preset under edit at
    /// the current band, with the bender's hands while a video is loaded; applying a
    /// candidate goes through [`App::roll_from`], as a roll, and closes the gallery;
    /// keeping one writes it to the preset folder and lists the folder again.
    fn lab(&mut self, ctx: &egui::Context, act: LabAct) {
        let place = |gallery: &Gallery, place: usize| {
            gallery
                .shown_candidates()
                .get(place)
                .map(|candidate| (*candidate).clone())
        };
        match act {
            LabAct::Open => {
                if !self.gallery.is_open() {
                    self.toggle_gallery(ctx);
                }
                self.gallery.set_mode(Mode::Lab);
            }
            LabAct::Roll { family, seed } => {
                let Some(camera) = self.camera.clone() else {
                    return;
                };
                self.gallery.set_family(family);
                let previous = self
                    .gallery
                    .candidates()
                    .first()
                    .map_or(self.roll_seed, |candidate| candidate.request.seed);
                let seed = seed.unwrap_or_else(|| roll::fresh_seed(previous));
                let first = Request {
                    scope: family.map_or(Scope::Camera, Scope::FamilyCamera),
                    band: self.band,
                    seed,
                    hands: self.video.is_some(),
                };
                self.gallery.roll(&self.snapshot(), &camera, first);
                let count = self.gallery.candidates().len() as u64;
                self.message = Message::info(format!(
                    "Rolled {count} candidates, each {}, {}, seeds {seed} to {}",
                    first.scope.noun(),
                    self.band,
                    seed + count.saturating_sub(1)
                ));
            }
            LabAct::Apply(at) => {
                let Some(candidate) = place(&self.gallery, at) else {
                    return;
                };
                self.roll_from(candidate.request, candidate.from.clone());
                if let Some(path) = candidate.kept.filter(|path| path.exists()) {
                    self.current = Current {
                        name: stem(&path),
                        path: Some(path),
                        saved: Some(self.preset.clone()),
                    };
                }
                self.gallery.close(ctx);
            }
            LabAct::Keep(at) => {
                if let Some(candidate) = place(&self.gallery, at) {
                    self.keep(&[candidate.id]);
                }
            }
            LabAct::KeepAll => {
                let ids: Vec<u64> = self
                    .gallery
                    .shown_candidates()
                    .iter()
                    .filter(|candidate| candidate.kept.is_none())
                    .map(|candidate| candidate.id)
                    .collect();
                self.keep(&ids);
            }
            LabAct::Discard(at) => {
                if let Some(candidate) = place(&self.gallery, at) {
                    self.gallery.discard(candidate.id);
                }
            }
            LabAct::DiscardRest => {
                let ids: Vec<u64> = self
                    .gallery
                    .shown_candidates()
                    .iter()
                    .filter(|candidate| candidate.kept.is_none())
                    .map(|candidate| candidate.id)
                    .collect();
                for id in ids {
                    self.gallery.discard(id);
                }
            }
        }
    }

    /// Keeps the lab's candidates `ids` as preset files and lists the preset folder again.
    fn keep(&mut self, ids: &[u64]) {
        let mut kept = Vec::with_capacity(ids.len());
        for &id in ids {
            match self.gallery.keep(id, &self.presets_dir) {
                Ok(path) => kept.push(path),
                Err(error) => {
                    self.message = Message::error(format!("{error:#}"));
                    self.rediscover_presets();
                    return;
                }
            }
        }
        self.message = match kept.as_slice() {
            [] => return,
            [path] => Message::info(format!(
                "Kept {} in {}",
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned()
                ),
                self.presets_dir.display()
            )),
            paths => Message::info(format!(
                "Kept {} presets in {}",
                paths.len(),
                self.presets_dir.display()
            )),
        };
        self.rediscover_presets();
    }

    /// Returns to the preset before the last roll, reset or preset change.
    pub fn back(&mut self) {
        if let Some(step) = self.history.back(self.snapshot()) {
            self.restore(step);
            self.message = Message::info("Back to the preset before");
        }
    }

    /// Returns to the preset "Back" left.
    pub fn forward(&mut self) {
        if let Some(step) = self.history.forward(self.snapshot()) {
            self.restore(step);
            self.message = Message::info("Forward to the preset after");
        }
    }

    /// The preset under edit.
    #[must_use]
    pub fn preset(&self) -> &Preset {
        &self.preset
    }

    /// The preset's name, file and saved state.
    #[must_use]
    pub fn current(&self) -> &Current {
        &self.current
    }

    /// The severity band of the next roll.
    #[must_use]
    pub fn band(&self) -> Band {
        self.band
    }

    /// The last roll, if any: its request and the preset it started from.
    #[must_use]
    pub fn last_roll(&self) -> Option<&Last> {
        self.last_roll.as_ref()
    }

    /// The presets "Back" and "Forward" return to.
    #[must_use]
    pub fn history(&self) -> &History {
        &self.history
    }

    fn load_preset_file(&mut self, path: PathBuf) {
        match presets::load_preset(&path) {
            Ok(preset) => {
                let name = stem(&path);
                let current = Current {
                    path: Some(path),
                    name,
                    saved: Some(preset.clone()),
                };
                self.adopt(preset, current);
            }
            Err(error) => self.message = Message::error(format!("{error:#}")),
        }
    }

    fn pick_shipped_preset(&mut self, entry: &Entry) {
        match presets::load_preset(&entry.path) {
            Ok(preset) => {
                let current = Current::unsaved(entry.name.clone(), &preset);
                self.adopt(preset, current);
            }
            Err(error) => self.message = Message::error(format!("{error:#}")),
        }
    }

    /// Lists the preset folder again; the gallery drops the thumbnails of changed files.
    fn rediscover_presets(&mut self) {
        if let Ok(list) = presets::discover(&self.presets_dir) {
            self.presets = list;
            self.gallery.refresh(&self.presets);
        }
    }

    /// The preset gallery: whether it is open, its tiles and its thumbnails.
    #[must_use]
    pub fn gallery(&self) -> &Gallery {
        &self.gallery
    }

    /// Opens the gallery on the preset folder as it is now, or closes it.
    ///
    /// Opening stops play, so the gallery shows the frame play stopped at.
    fn toggle_gallery(&mut self, ctx: &egui::Context) {
        if self.gallery.is_open() {
            self.gallery.close(ctx);
            return;
        }
        self.stop_play();
        self.rediscover_presets();
        self.gallery
            .open(&self.presets, &self.preset.camera, &self.current.name);
    }

    /// Acts on what the user did in the gallery: closes it, applies a preset and closes it, or acts in the lab.
    fn gallery_pick(&mut self, ctx: &egui::Context, pick: Pick) {
        match pick {
            Pick::Stay => return,
            Pick::Close => {}
            Pick::Apply(entry) => self.pick_shipped_preset(&entry),
            Pick::Lab(act) => return self.lab(ctx, act),
        }
        self.gallery.close(ctx);
    }

    /// Asks the render worker for the gallery's next thumbnails while it is open.
    ///
    /// Waits while the chosen video frame is still being decoded, so no thumbnail is
    /// rendered of a frame about to be replaced.
    fn request_thumbnails(&mut self) {
        self.gallery.set_camera(&self.preset.camera);
        if !self.gallery.is_open() || self.waiting.is_some() {
            return;
        }
        if self
            .video
            .as_ref()
            .is_some_and(|video| video.loaded != video.index)
        {
            return;
        }
        let (Some(camera), Some(loaded), Some(worker)) = (&self.camera, &self.loaded, &self.worker)
        else {
            return;
        };
        while let Some(job) = self.gallery.next_request(camera, &loaded.source.scene) {
            if !worker.submit(Render::Thumbnail(job)) {
                self.message = Message::error("the renderer stopped; restart the app");
                return;
            }
        }
    }

    fn save_preset(&mut self, ask: bool) {
        let path = match (&self.current.path, ask) {
            (Some(path), false) => Some(path.clone()),
            _ => presets::pick_save(&self.current),
        };
        let Some(path) = path else {
            return;
        };
        match presets::save_preset(&path, &self.preset) {
            Ok(()) => {
                self.message = Message::info(format!("Saved {}", path.display()));
                self.current = Current {
                    name: stem(&path),
                    path: Some(path),
                    saved: Some(self.preset.clone()),
                };
                self.rediscover_presets();
            }
            Err(error) => self.message = Message::error(format!("{error:#}")),
        }
    }

    /// Chooses video frame `index` and renders it, decoding it first if needed.
    fn choose_frame(&mut self, index: u64) {
        let Some(video) = &mut self.video else {
            return;
        };
        let index = index.min(video.clip.last());
        if index == video.index && video.loaded == index {
            return;
        }
        video.index = index;
        self.render_chosen(true);
    }

    /// Renders the chosen video frame: at once if its scene is at hand, else once decoded.
    fn render_chosen(&mut self, preview: bool) {
        let Some(video) = &mut self.video else {
            return;
        };
        let index = video.index;
        if video.loaded == index {
            self.request(preview);
        } else if let Some(frame) = video.cache.get(index).cloned() {
            self.use_frame(index, frame);
            self.request(preview);
        } else {
            let submitted = video
                .decoder
                .as_ref()
                .is_some_and(|decoder| decoder.submit(index));
            if submitted {
                self.waiting = Some(preview);
            } else {
                self.message = Message::error("the video decoder stopped; open the video again");
            }
        }
    }

    /// Puts decoded frame `index` in front of the lens.
    fn use_frame(&mut self, index: u64, frame: VideoFrame) {
        if let (Some(video), Some(loaded)) = (&mut self.video, &mut self.loaded) {
            loaded.source.scene = frame.scene;
            loaded.original.set(frame.original);
            video.loaded = index;
            self.gallery.scene_changed();
        }
    }

    /// Steps the chosen frame by `delta` frames, stopping play first.
    fn step(&mut self, delta: i64) {
        self.stop_play();
        if let Some(video) = &self.video {
            let index = video.index.saturating_add_signed(delta);
            self.choose_frame(index);
        }
    }

    /// Starts or stops playing the video through the preview simulator.
    fn toggle_play(&mut self, ctx: &egui::Context) {
        let Some(video) = &mut self.video else {
            return;
        };
        if video.play.is_some() {
            self.stop_play();
            return;
        }
        let from = if video.index >= video.clip.last() {
            0
        } else {
            video.index + 1
        };
        let source = [video.clip.info.width, video.clip.info.height];
        let aspect = self
            .timing
            .as_ref()
            .map_or(source, |timing| [timing.output_width, timing.output_height]);
        let dimension = video::preview_dimension(source, aspect);
        let waker = ctx.clone();
        match PlayStream::start(&video.clip, from, Some(dimension), move || {
            waker.request_repaint();
        }) {
            Ok(stream) => {
                video.play = Some(Play {
                    stream,
                    in_flight: None,
                    times: VecDeque::with_capacity(RATE_WINDOW + 1),
                });
                self.settle = None;
                self.waiting = None;
            }
            Err(error) => self.message = Message::error(format!("cannot play: {error}")),
        }
    }

    /// Stops play and renders the frame it stopped at in full.
    fn stop_play(&mut self) {
        let stopped = self
            .video
            .as_mut()
            .is_some_and(|video| video.play.take().is_some());
        if stopped {
            self.render_chosen(false);
        }
    }

    /// Sends the next played frame to the renderer once the previous one is back.
    fn drive_play(&mut self) {
        let (Some(video), Some(camera), Some(worker), Some(loaded)) = (
            &mut self.video,
            &self.camera,
            &self.worker,
            &mut self.loaded,
        ) else {
            return;
        };
        let Some(play) = &mut video.play else {
            return;
        };
        if play.in_flight.is_some() {
            return;
        }
        let failure = match play.stream.next() {
            Next::Frame(index, frame) => {
                loaded.original.set(frame.original);
                let generation = self.generations.issue();
                let job = Job {
                    generation,
                    scene: frame.scene,
                    camera: Arc::clone(camera),
                    preset: self.preset.clone(),
                    preview: true,
                    power_cycle: self.power_cycle,
                    time_s: video.clip.time_s(index),
                };
                if worker.submit(Render::Render(job)) {
                    play.in_flight = Some((generation, index));
                    self.latest_full = false;
                    None
                } else {
                    Some(Message::error("the renderer stopped; restart the app"))
                }
            }
            Next::Waiting => return,
            Next::Ended => Some(Message::default()),
            Next::Failed(message) => Some(Message::error(format!("cannot play: {message}"))),
        };
        if let Some(message) = failure {
            if !message.text.is_empty() {
                self.message = message;
            }
            self.stop_play();
        }
    }

    /// Opens the video export form for the clip on screen.
    fn open_export_dialog(&mut self) {
        let Some(video) = &self.video else {
            return;
        };
        let directory = video.clip.path.parent().unwrap_or_else(|| Path::new("."));
        let output = directory.join(format!(
            "{}-{}.mp4",
            stem(&video.clip.path),
            self.current.name
        ));
        self.dialog = Some(Dialog::new(&video.clip, &output, 0.0));
    }

    /// Shows the export form, if open, and starts the export it asks for.
    fn show_dialog(&mut self, ctx: &egui::Context) {
        let (Some(dialog), Some(video)) = (&mut self.dialog, &self.video) else {
            self.dialog = None;
            return;
        };
        let current_s = video.clip.time_s(video.index);
        let timing = self.timing.as_ref();
        let response = egui::Modal::new(egui::Id::unique("export-video")).show(ctx, |ui| {
            ui.set_width(theme::GRID * 60.0);
            dialog.show(ui, &video.clip, timing, current_s)
        });
        let choice = if response.should_close() {
            Choice::Close
        } else {
            response.inner
        };
        match choice {
            Choice::Open => {}
            Choice::Close => self.dialog = None,
            Choice::Export => self.start_export(ctx),
        }
    }

    /// Starts the video export the form describes.
    fn start_export(&mut self, ctx: &egui::Context) {
        let (Some(dialog), Some(video), Some(camera)) = (&self.dialog, &self.video, &self.camera)
        else {
            return;
        };
        let settings = match dialog.settings(&video.clip, camera, &self.preset) {
            Ok(settings) => settings,
            Err(error) => {
                self.message = Message::error(format!("{error:#}"));
                return;
            }
        };
        let output = settings.output.display().to_string();
        let waker = ctx.clone();
        match Export::start(settings, move || waker.request_repaint()) {
            Ok(job) => {
                self.exporting = Some(job);
                self.dialog = None;
                self.message = Message::info(format!("Exporting {output}…"));
            }
            Err(error) => {
                self.message = Message::error(format!("cannot start the export: {error}"));
            }
        }
    }

    /// Carries out a keyboard shortcut.
    ///
    /// While the gallery covers the viewport, the single keys of the viewport and the
    /// video do nothing.
    fn perform(&mut self, ctx: &egui::Context, action: Action) {
        let hidden = matches!(
            action,
            Action::Fit
                | Action::OneToOne
                | Action::NewSeed
                | Action::PreviousFrame
                | Action::NextFrame
                | Action::Play
        );
        if hidden && self.gallery.is_open() {
            return;
        }
        match action {
            Action::Open => {
                if let Some(path) = io::pick_source() {
                    self.open(ctx, path);
                }
            }
            Action::SavePreset => self.save_preset(false),
            Action::SavePresetAs => self.save_preset(true),
            Action::ExportImage => self.ask_export_image(ctx),
            Action::Fit => self.view.fit(),
            Action::OneToOne => {
                let content = self.content_size().unwrap_or(Vec2::ZERO);
                self.view.actual_pixels(content, ctx.pixels_per_point());
            }
            Action::NewSeed => self.preset.seed = panels::readout::new_seed(self.preset.seed),
            Action::PreviousFrame => self.step(-1),
            Action::NextFrame => self.step(1),
            Action::Play => self.toggle_play(ctx),
            Action::Gallery => self.toggle_gallery(ctx),
            Action::NewCamera => self.roll(Scope::Camera),
            Action::Back => self.back(),
            Action::Forward => self.forward(),
        }
    }

    /// The window title: the file, the preset and an asterisk for unsaved changes.
    fn window_title(&self) -> String {
        let edited = if self.current.is_edited(&self.preset) {
            "*"
        } else {
            ""
        };
        match &self.loaded {
            Some(loaded) => format!(
                "{} — {}{edited} — {}",
                loaded.source.name(),
                self.current.name,
                crate::TITLE
            ),
            None => format!("{}{edited} — {}", self.current.name, crate::TITLE),
        }
    }

    /// The size of the full render, which the viewport shows whatever is on screen.
    fn content_size(&self) -> Option<Vec2> {
        if let Some(timing) = &self.timing {
            return Some(egui::vec2(
                timing.output_width as f32,
                timing.output_height as f32,
            ));
        }
        if let Some(shown) = &self.shown {
            return Some(egui::vec2(
                shown.frame.width() as f32,
                shown.frame.height() as f32,
            ));
        }
        self.loaded.as_ref().map(|loaded| {
            egui::vec2(
                loaded.source.scene.width() as f32,
                loaded.source.scene.height() as f32,
            )
        })
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if ui
                .button("Open…")
                .on_hover_text(format!(
                    "Open an image or a video ({})",
                    Action::Open.label()
                ))
                .clicked()
                && let Some(path) = io::pick_source()
            {
                self.open(&ctx, path);
            }
            if ui.button("Load preset…").clicked()
                && let Some(path) = presets::pick_open()
            {
                self.load_preset_file(path);
            }
            let save = ui
                .button("Save preset")
                .on_hover_text(match &self.current.path {
                    Some(path) => format!(
                        "Save to {} ({})",
                        path.display(),
                        Action::SavePreset.label()
                    ),
                    None => format!("Save to a new file ({})", Action::SavePreset.label()),
                });
            if save.clicked() {
                self.save_preset(false);
            }
            if ui
                .button("Save as…")
                .on_hover_text(format!(
                    "Save to a new file ({})",
                    Action::SavePresetAs.label()
                ))
                .clicked()
            {
                self.save_preset(true);
            }
            let can_export = self.loaded.is_some() && self.camera.is_some();
            let export = ui
                .add_enabled(can_export, egui::Button::new("Export image…"))
                .on_hover_text(format!(
                    "Write the full render as PNG or JPEG ({})",
                    Action::ExportImage.label()
                ));
            if export.clicked() {
                self.ask_export_image(&ctx);
            }
            let can_export_video = self.video.is_some() && can_export && self.exporting.is_none();
            let export_video = ui
                .add_enabled(can_export_video, egui::Button::new("Export video…"))
                .on_hover_text("Render the clip through the camera into a video file")
                .on_disabled_hover_text(if self.exporting.is_some() {
                    "An export is running"
                } else {
                    "Open a video to export one"
                });
            if export_video.clicked() {
                self.open_export_dialog();
            }
            ui.separator();
            self.pickers(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let content = self.content_size().unwrap_or(Vec2::ZERO);
                if ui
                    .button("1:1")
                    .on_hover_text(format!(
                        "One image pixel per screen pixel ({})",
                        Action::OneToOne.label()
                    ))
                    .clicked()
                {
                    self.view
                        .actual_pixels(content, ui.ctx().pixels_per_point());
                }
                if ui
                    .selectable_label(self.view.is_fit(), "Fit")
                    .on_hover_text(format!("Fit the image ({})", Action::Fit.label()))
                    .clicked()
                {
                    self.view.fit();
                }
            });
        });
    }

    fn pickers(&mut self, ui: &mut Ui) {
        let labelled = ui.ctx().content_rect().width() >= LABELLED_TOOLBAR;
        if labelled {
            ui.label(RichText::new("Camera").color(theme::TEXT_WEAK));
        }
        let mut camera_choice = None;
        ComboBox::from_id_salt("camera")
            .selected_text(self.preset.camera.clone())
            .width(theme::GRID * 10.0)
            .show_ui(ui, |ui| {
                for entry in &self.cameras {
                    if ui
                        .selectable_label(entry.name == self.preset.camera, entry.name.as_str())
                        .clicked()
                    {
                        camera_choice = Some(entry.name.clone());
                    }
                }
            })
            .response
            .on_hover_text("The camera the preset names");
        if let Some(name) = camera_choice
            && name != self.preset.camera
        {
            self.select_camera(&name);
        }

        if labelled {
            ui.label(RichText::new("Preset").color(theme::TEXT_WEAK));
        }
        let state = self.current.state(&self.preset);
        let mut preset_choice = None;
        let shown = format!("{}{state}", self.current.name);
        // A rolled camera's name is long: the picker keeps its width and cuts the name.
        let width = theme::GRID * 18.0;
        let height = ui.spacing().interact_size.y;
        let presets = &self.presets;
        let current = &self.current.name;
        let picker = ui
            .allocate_ui_with_layout(
                egui::vec2(width, height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ComboBox::from_id_salt("preset")
                        .selected_text(shown.as_str())
                        .width(width)
                        .truncate()
                        .show_ui(ui, |ui| {
                            for entry in presets {
                                if ui
                                    .selectable_label(entry.name == *current, entry.name.as_str())
                                    .clicked()
                                {
                                    preset_choice = Some(entry.clone());
                                }
                            }
                        })
                },
            )
            .inner;
        let mut hover = shown.clone();
        if let Some(description) = &self.preset.description {
            hover = format!("{hover}\n{description}");
        }
        picker.response.on_hover_text(hover);
        if let Some(entry) = preset_choice {
            self.pick_shipped_preset(&entry);
        }
        if ui
            .selectable_label(self.gallery.is_open(), "Gallery")
            .on_hover_text(format!(
                "Every preset for the camera on the loaded image ({})",
                Action::Gallery.label()
            ))
            .clicked()
        {
            let ctx = ui.ctx().clone();
            self.toggle_gallery(&ctx);
        }
        // The rest of the row, less the view buttons on the right.
        let width = ui.available_width() - VIEW_BUTTONS;
        if let Some(description) = self
            .preset
            .description
            .as_ref()
            .filter(|_| width >= DESCRIPTION_MIN)
        {
            let height = ui.spacing().interact_size.y;
            ui.allocate_ui_with_layout(
                egui::vec2(width, height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(description).color(theme::TEXT_WEAK))
                            .truncate(),
                    )
                    .on_hover_text(description.as_str());
                },
            );
        }
    }

    /// The Randomize bar: the severity band, a new camera, the families, back and forward, the seed.
    fn randomize_bar(&mut self, ui: &mut Ui) {
        let can_roll = self.camera.is_some();
        let band = self.band;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Randomize").color(theme::TEXT_WEAK))
                .on_hover_text("Roll the camera's circuits: a whole new camera, or one family of them, at the severity picked here; every block's dice rolls the block alone");
            for choice in Band::ALL {
                if ui
                    .selectable_label(band == choice, band_title(choice))
                    .on_hover_text(band_hover(choice))
                    .clicked()
                {
                    self.band = choice;
                }
            }
            ui.separator();
            let video = self.video.is_some();
            let hands = if video {
                "; with a video loaded, the bender's hands too, from the same seed and band"
            } else {
                ""
            };
            let camera = ui
                .add_enabled(can_roll, egui::Button::new("New camera"))
                .on_hover_text(format!(
                    "Roll a whole new camera at the {band} severity: a story of what the bender did, its circuits with their values and a name; the readout and the scene stay as set{hands} ({})",
                    Action::NewCamera.label()
                ));
            if video {
                ui.label(RichText::new("+ hands").small().color(theme::ACCENT))
                    .on_hover_text("With a video loaded, New camera and the lab's candidates also roll the bender's hands, [drift], from the camera's seed and band; the Drift panel at the end of the inspector shows them. With a still they roll none, since a still shows no hands.");
            }
            if camera.clicked() {
                self.roll(Scope::Camera);
            }
            for family in Family::ALL {
                let sections: Vec<&str> = family.sections().iter().map(|section| section.name()).collect();
                let button = ui
                    .add_enabled(can_roll, egui::Button::new(family_title(family)).small())
                    .on_hover_text(format!(
                        "Roll the {} family anew ({}) at the {band} severity; every other section and the seed stay",
                        family.name(),
                        sections.join(", ")
                    ));
                if button.clicked() {
                    self.roll(Scope::Family(family));
                }
            }
            ui.separator();
            let back = ui
                .add_enabled(self.history.can_back(), egui::Button::new("Back"))
                .on_hover_text(format!(
                    "Return to the preset before the last roll, reset or preset change ({})",
                    Action::Back.label()
                ));
            if back.clicked() {
                self.back();
            }
            let forward = ui
                .add_enabled(self.history.can_forward(), egui::Button::new("Forward"))
                .on_hover_text(format!(
                    "Return to the preset Back left ({})",
                    Action::Forward.label()
                ));
            if forward.clicked() {
                self.forward();
            }
            ui.separator();
            let hover = match &self.last_roll {
                Some(last) => format!(
                    "The seed of the last roll, {} at the {} severity: type another and press Enter, or click the arrow, to roll it again from the same preset with that seed",
                    last.request.scope.noun(),
                    last.request.band
                ),
                None => "Type a seed and press Enter, or click the arrow, to roll a new camera with it".to_owned(),
            };
            ui.label(RichText::new("Seed").color(theme::TEXT_WEAK)).on_hover_text(&hover);
            let field = ui
                .add_enabled(
                    can_roll,
                    egui::DragValue::new(&mut self.roll_seed)
                        .range(0..=u64::from(u32::MAX))
                        .clamp_existing_to_range(false)
                        .speed(0.2),
                )
                .on_hover_text(&hover);
            let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let again = ui
                .add_enabled(can_roll, egui::Button::new("↻").small())
                .on_hover_text(&hover);
            if entered || again.clicked() {
                self.reroll(self.roll_seed);
            }
        });
    }

    /// The bar above the status line for a video: step, play, the scrubber and the time.
    fn transport(&mut self, ui: &mut Ui) -> Edit {
        let mut edit = Edit::default();
        let Some(video) = &self.video else {
            return edit;
        };
        let playing = video.play.is_some();
        let rate = video.play.as_ref().and_then(Play::rate);
        let clip = &video.clip;
        let mut index = video.index;
        let mut action = None;
        ui.horizontal(|ui| {
            if ui
                .button("◁")
                .on_hover_text(format!(
                    "Previous frame ({})",
                    Action::PreviousFrame.label()
                ))
                .clicked()
            {
                action = Some(Transport::Step(-1));
            }
            let (symbol, hover) = if playing {
                ("■", "Stop playing")
            } else {
                ("▶", "Play through the preview camera, every frame in turn")
            };
            if ui
                .button(symbol)
                .on_hover_text(format!("{hover} ({})", Action::Play.label()))
                .clicked()
            {
                action = Some(Transport::TogglePlay);
            }
            if ui
                .button("▷")
                .on_hover_text(format!("Next frame ({})", Action::NextFrame.label()))
                .clicked()
            {
                action = Some(Transport::Step(1));
            }
            let readout = format!(
                "{} / {}",
                video::timecode(clip.time_s(index)),
                video::timecode(clip.duration_s())
            );
            let counter = format!("frame {} / {}", index + 1, clip.frames);
            let reserve = theme::GRID * 34.0;
            ui.spacing_mut().slider_width =
                (ui.available_width() - reserve).max(theme::GRID * 12.0);
            let response = ui
                .add(Slider::new(&mut index, 0..=clip.last()).show_value(false))
                .on_hover_text("Scrub through the clip; the full render follows when you let go");
            if response.changed() {
                action = Some(Transport::Seek(index));
            }
            edit.dragging |= response.dragged();
            edit.released |= response.drag_stopped();
            ui.label(RichText::new(readout).monospace().color(theme::TEXT));
            ui.label(RichText::new(counter).color(theme::TEXT_WEAK));
            if let Some(rate) = rate {
                ui.label(RichText::new(format!("{rate:.1} fps")).color(theme::ACCENT));
            }
        });
        let ctx = ui.ctx().clone();
        match action {
            Some(Transport::Step(delta)) => self.step(delta),
            Some(Transport::TogglePlay) => self.toggle_play(&ctx),
            Some(Transport::Seek(index)) => {
                if let Some(video) = &mut self.video {
                    video.play = None;
                }
                self.choose_frame(index);
            }
            None => {}
        }
        edit
    }

    fn status_line(&self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let weak = |text: String| RichText::new(text).color(theme::TEXT_WEAK);
            match &self.loaded {
                Some(loaded) => {
                    ui.label(loaded.source.name());
                    let (width, height) = match &self.video {
                        Some(video) => (video.clip.info.width, video.clip.info.height),
                        None => (loaded.source.scene.width(), loaded.source.scene.height()),
                    };
                    ui.label(weak(format!(
                        "{width} × {height} px, {}",
                        file_size(loaded.source.bytes)
                    )));
                }
                None => {
                    ui.label(weak("No image".to_owned()));
                }
            }
            if let Some(video) = &self.video {
                ui.separator();
                ui.label(weak(format!(
                    "frame {} / {}, {}",
                    video.index + 1,
                    video.clip.frames,
                    video::timecode(video.clip.time_s(video.index))
                )));
            }
            if let Some(shown) = &self.shown {
                ui.separator();
                ui.label(weak(format!(
                    "sensor {} × {}",
                    shown.sensor[0], shown.sensor[1]
                )));
                ui.separator();
                let playing = self
                    .video
                    .as_ref()
                    .is_some_and(|video| video.play.is_some());
                let kind = match (playing, shown.preview) {
                    (true, _) => "playing",
                    (false, true) => "preview",
                    (false, false) => "full",
                };
                ui.label(RichText::new(kind).color(if shown.preview {
                    theme::TEXT_WEAK
                } else {
                    theme::ACCENT
                }));
                ui.label(weak(format!(
                    "{} × {}, {:.0} ms",
                    shown.frame.width(),
                    shown.frame.height(),
                    shown.elapsed.as_secs_f64() * 1e3
                )));
            }
            self.notices(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let zoom = match self.content_size() {
                    Some(content) if !self.view.is_fit() => format!(
                        "{:.0} %",
                        self.view.zoom(self.view_rect, content)
                            * ui.ctx().pixels_per_point()
                            * 100.0
                    ),
                    _ => "fit".to_owned(),
                };
                ui.label(weak(zoom));
                if let Some(job) = &self.exporting {
                    ui.separator();
                    export_progress(ui, job);
                }
            });
        });
    }

    /// The status line's notices: a recent circuit reset, work in progress, the message.
    fn notices(&self, ui: &mut Ui) {
        if self
            .circuit_reset
            .is_some_and(|at| at.elapsed() < CIRCUIT_RESET_NOTICE)
        {
            ui.separator();
            ui.label(RichText::new("circuit reset").color(theme::ACCENT))
                .on_hover_text(
                    "The bus wiring changed, so the bend's capacitor and gates started from power-on",
                );
        }
        let busy = self.generations.is_pending()
            || self.gallery.is_busy()
            || self.opening.is_some()
            || self.writing.is_some()
            || self.waiting.is_some();
        if busy {
            ui.spinner();
        }
        if let Some(error) = &self.render_error {
            ui.separator();
            ui.label(RichText::new(error).color(theme::ERROR));
        } else if !self.message.text.is_empty() {
            ui.separator();
            let colour = if self.message.error {
                theme::ERROR
            } else {
                theme::TEXT
            };
            ui.label(RichText::new(&self.message.text).color(colour));
        }
    }

    /// The strip and the panels; returns what the user did and what a block's dice or reset asked.
    fn inspector(&mut self, ui: &mut Ui) -> (Edit, Option<Ask>) {
        let mut edit = Edit::default();
        if let Some(panel) = panels::strip::show(ui, &self.preset) {
            // The panels below scroll on the next pass.
            self.scroll_to = Some(Target::Panel(panel));
            ui.ctx().request_repaint();
        }
        ui.add_space(theme::GRID * 0.5);
        ui.separator();
        let target = self.scroll_to.take();
        let (Some(base), Some(ranges)) = (self.camera.clone(), self.ranges.clone()) else {
            panels::hint(ui, "No camera is loaded.");
            return (edit, None);
        };
        let mut bench = Bench::new(&ranges, self.band, target);
        let width = self
            .timing
            .as_ref()
            .map_or(f64::from(base.sensor.native_width), |timing| {
                f64::from(timing.developed_size().0)
            });
        let timing = self.timing.clone();
        let mode = self.preset.readout.mode;
        let bench = &mut bench;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().slider_width = panels::SLIDER_WIDTH;
                ui.add_space(theme::GRID);
                edit |= section(ui, target, PanelId::Scene, |ui| {
                    panels::scene::show(ui, &mut self.preset.scene)
                });
                edit |= section(ui, target, PanelId::Optics, |ui| {
                    self.panels.optics.show(ui, bench, &base)
                });
                edit |= section(ui, target, PanelId::Sensor, |ui| {
                    let mut edit = panels::sensor::show(ui, bench, &mut self.preset, &base);
                    edit |= self.panels.sensor.show(ui, bench, &base);
                    edit |= self.panels.leak.show(ui, bench, &base);
                    edit
                });
                edit |= section(ui, target, PanelId::Readout, |ui| {
                    self.panels.readout.show(
                        ui,
                        &mut self.preset,
                        &base,
                        timing.as_ref(),
                        self.running,
                    )
                });
                edit |= section(ui, target, PanelId::Clocks, |ui| {
                    self.panels.clocks.show(ui, bench, &base, timing.as_ref())
                });
                edit |= section(ui, target, PanelId::Afe, |ui| {
                    let mut edit = self.panels.afe.show(ui, bench, timing.as_ref());
                    edit |= self.panels.reset.show(ui, bench, &base);
                    edit |= self.panels.serial.show(ui, bench, &base);
                    edit
                });
                edit |= section(ui, target, PanelId::Bus, |ui| {
                    self.panels.bus.show(ui, bench)
                });
                edit |= section(ui, target, PanelId::Clock, |ui| {
                    self.panels
                        .reclock
                        .show(ui, bench, &base, mode, timing.as_ref())
                });
                edit |= section(ui, target, PanelId::Processor, |ui| {
                    let jpeg = target == Some(Target::Panel(PanelId::Jpeg));
                    panels::isp::show(ui, bench, &mut self.preset, &base, width, jpeg)
                });
                edit |= section(ui, target, PanelId::Memory, |ui| {
                    self.panels.memory.show(ui, bench, &base)
                });
                if target == Some(Target::Panel(PanelId::Power)) {
                    ui.scroll_to_cursor(Some(Align::TOP));
                }
                edit |= ui
                    .push_id(PanelId::Power, |ui| self.panels.rail.show(ui, bench, &base))
                    .inner;
                ui.add_space(theme::GRID);
                ui.separator();
                ui.add_space(theme::GRID);
                let take = Take {
                    video: self.video.is_some(),
                    hold: self.shown.as_ref().and_then(|shown| {
                        shown
                            .hold
                            .as_ref()
                            .map(|hold| (hold.time_s, shown.moved.as_slice()))
                    }),
                };
                edit |= ui
                    .push_id(PanelId::Drift, |ui| {
                        self.panels.drift.show(ui, bench, &take)
                    })
                    .inner;
                ui.add_space(theme::GRID * 2.0);
            });
        self.knobs = bench.take_drawn();
        (edit, bench.asked())
    }

    fn central(&mut self, ui: &mut Ui, show_original: bool) {
        let ctx = ui.ctx().clone();
        if self.gallery.is_open() {
            let rect = ui.available_rect_before_wrap();
            let aspect = self
                .loaded
                .as_ref()
                .and(self.content_size())
                .map(|size| size.x / size.y.max(1.0));
            let hands = self.video.is_some();
            let pick = self.gallery.show(ui, aspect, &mut self.band, hands);
            self.gallery_pick(&ctx, pick);
            drop_overlay(ui, rect);
            return;
        }
        let Some(loaded) = &self.loaded else {
            self.empty_state(ui, &ctx);
            return;
        };
        let content = self.content_size().unwrap_or(Vec2::splat(1.0));
        let render = self.shown.as_ref().and(self.texture.as_ref());
        let picture = match render {
            Some(texture) if !show_original => Picture::Render(texture),
            _ => Picture::Original(&loaded.original),
        };
        let response = viewport::show(ui, &mut self.view, content, Some(picture));
        self.view_rect = response.rect;
        let label = if show_original {
            Some("Original")
        } else if render.is_some() {
            None
        } else if self.camera.is_none() {
            Some("Original; no camera loaded")
        } else if self.render_error.is_some() {
            Some("Original; the render failed")
        } else {
            Some("Original, rendering…")
        };
        if let Some(label) = label {
            ui.painter().text(
                response.rect.left_top() + egui::vec2(theme::GRID * 1.5, theme::GRID * 1.5),
                Align2::LEFT_TOP,
                label,
                egui::TextStyle::Body.resolve(ui.style()),
                theme::TEXT,
            );
        }
        drop_overlay(ui, response.rect);
    }

    fn empty_state(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let rect = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme::CANVAS);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.add_space((rect.height() / 2.0 - theme::GRID * 8.0).max(0.0));
                ui.label(
                    RichText::new("Open a photo or a video to put it in front of the lens")
                        .text_style(egui::TextStyle::Heading)
                        .color(theme::TEXT),
                );
                ui.add_space(theme::GRID);
                if ui.button("Open…").clicked()
                    && let Some(path) = io::pick_source()
                {
                    self.open(ctx, path);
                }
                if let Some(sample) = presets::sample_photo() {
                    ui.add_space(theme::GRID * 0.5);
                    if ui.button("Open the sample photo").clicked() {
                        self.open(ctx, sample);
                    }
                }
                ui.add_space(theme::GRID);
                ui.label(RichText::new("or drop a file on the window").color(theme::TEXT_WEAK));
            });
        });
        drop_overlay(ui, rect);
    }
}

impl eframe::App for App {
    /// Takes in renders, frames, file operations and exports, and schedules the full render.
    ///
    /// eframe calls this before every `ui` pass and also while the window is
    /// hidden or its redraws are withheld, when `ui` is not called at all; so a render
    /// that finishes while nothing is drawn still lands, and the screenshot switch, whose
    /// request makes eframe paint even a hidden window, still fires.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.request_thumbnails();
        self.settle(ctx, self.dragging);
        if self.exporting.is_some() {
            ctx.request_repaint_after(EXPORT_REFRESH);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Play renders only while the window is drawn; `logic` has taken in the replies.
        self.drive_play();
        // Everything below may change the preset: shortcuts, file pickers, panels, camera choice.
        let before = self.preset.clone();
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        });
        if let Some(path) = dropped.filter(|path| !path.as_os_str().is_empty()) {
            let is_preset = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
            if is_preset {
                self.load_preset_file(path);
            } else {
                self.open(&ctx, path);
            }
        }
        // The gallery takes its arrows, Enter and Escape before the shortcuts see them.
        if self.dialog.is_none() {
            let pick = self.gallery.keys(&ctx);
            self.gallery_pick(&ctx, pick);
        }
        let actions = if self.dialog.is_none() {
            shortcuts::take(&ctx)
        } else {
            Vec::new()
        };
        let show_original = self.dialog.is_none() && shortcuts::holding_original(&ctx);
        for action in actions {
            self.perform(&ctx, action);
        }

        let bar = egui::Frame::new()
            .fill(theme::PANEL)
            .inner_margin(Margin::symmetric(
                theme::GRID as i8,
                (theme::GRID * 0.75) as i8,
            ));
        Panel::top("toolbar")
            .frame(bar)
            .show(ui, |ui| self.toolbar(ui));
        Panel::top("randomize")
            .frame(bar)
            .show(ui, |ui| self.randomize_bar(ui));
        Panel::bottom("status")
            .frame(bar)
            .show(ui, |ui| self.status_line(ui));
        let mut edit = Edit::default();
        if self.video.is_some() {
            edit |= Panel::bottom("transport")
                .frame(bar)
                .show(ui, |ui| self.transport(ui))
                .inner;
        }
        let (inspected, asked) = Panel::right("inspector")
            .resizable(true)
            .default_size(INSPECTOR_WIDTH)
            .min_size(INSPECTOR_WIDTH - theme::GRID * 4.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .inner_margin(Margin::same(theme::GRID as i8 * 2)),
            )
            .show(ui, |ui| self.inspector(ui))
            .inner;
        edit |= inspected;
        CentralPanel::no_frame().show(ui, |ui| self.central(ui, show_original));
        self.show_dialog(&ctx);

        if edit.changed {
            self.panels.apply(&mut self.preset);
        }
        match asked {
            Some(Ask::Roll(block)) => self.roll(Scope::Block(block)),
            Some(Ask::Reset(block)) => self.reset_block(block),
            Some(Ask::RollHands) => self.roll(Scope::Hands),
            Some(Ask::ResetHands) => self.reset_hands(),
            None => {}
        }
        if edit.power_cycle {
            self.power_cycle += 1;
            self.running = None;
            self.refresh_timing();
            self.request(false);
        } else if self.preset != before {
            self.refresh_timing();
            self.request(true);
        }
        if edit.released && self.settle.is_some() {
            self.request(false);
        }
        self.dragging = edit.dragging;
        self.settle(&ctx, edit.dragging);
        // A gallery opened in this pass asks for its first thumbnails at once.
        self.request_thumbnails();
        let title = self.window_title();
        if title != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

/// What a severity band rolls, for its hover text.
fn band_hover(band: Band) -> String {
    let [low, high] = band.span();
    let what = match band {
        Band::Gentle => "a photograph with something wrong with it",
        Band::Broken => "strong damage over a scene that still reads",
        Band::Wrecked => "destruction that still shows there was a scene",
        Band::Explore => "anything from gentle to wrecked",
    };
    format!(
        "Rolls make {what}: one severity from {low} to {high} sets every value of the roll, the dice's too"
    )
}

/// Draws one inspector panel, scrolled into view if `target` asks for it, and a separator.
///
/// The panel's widgets take their ids under the panel's own, so a line that comes or
/// goes in a panel above, such as a readout that a render or an opened file brings,
/// changes no id below it, and a click pressed before it and released after it still
/// reaches the control it pressed.
fn section(
    ui: &mut Ui,
    target: Option<Target>,
    id: PanelId,
    show: impl FnOnce(&mut Ui) -> Edit,
) -> Edit {
    if target == Some(Target::Panel(id)) {
        ui.scroll_to_cursor(Some(Align::TOP));
    }
    let edit = ui.push_id(id, show).inner;
    ui.add_space(theme::GRID);
    ui.separator();
    ui.add_space(theme::GRID);
    edit
}

/// The export's progress bar, rate, time left and cancel button, right to left.
fn export_progress(ui: &mut Ui, job: &Export) {
    let progress = job.progress();
    if job.is_cancelling() {
        ui.label(RichText::new("cancelling…").color(theme::TEXT_WEAK));
    } else if ui
        .small_button("Cancel")
        .on_hover_text(format!("Stop exporting {}", job.output().display()))
        .clicked()
    {
        job.cancel();
    }
    let rate = if progress.total.is_some_and(|total| progress.done >= total) {
        "finishing the file".to_owned()
    } else {
        let left = progress
            .eta()
            .map_or_else(String::new, |eta| format!(", {} left", export::clock(eta)));
        format!("{:.1} fps{left}", progress.rate())
    };
    ui.label(RichText::new(rate).color(theme::TEXT_WEAK));
    let text = match progress.total {
        Some(total) => format!("{} / {total}", progress.done),
        None => format!("{}", progress.done),
    };
    ui.add(
        ProgressBar::new(progress.fraction().unwrap_or(0.0))
            .desired_width(theme::GRID * 20.0)
            .text(text),
    );
    ui.label(RichText::new("Exporting").color(theme::TEXT));
}

/// Darkens `rect` and asks for a drop while files hover over the window.
fn drop_overlay(ui: &Ui, rect: egui::Rect) {
    let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    if hovering {
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            CornerRadius::ZERO,
            egui::Color32::from_black_alpha(160),
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Drop to open",
            egui::TextStyle::Heading.resolve(ui.style()),
            theme::ACCENT,
        );
    }
}

/// Saves the next painted frame of the window to `path` as PNG, then closes the window.
///
/// The window is brought to the front first: macOS does not redraw a window that other
/// windows cover completely, as one started from a background shell may be, and the
/// screenshot is taken only when the window is painted.
fn save_screenshot(ctx: &egui::Context, path: PathBuf) {
    ctx.send_viewport_cmd(ViewportCommand::Focus);
    let closer = ctx.clone();
    ctx.request_screenshot(move |image| {
        let [width, height] = image.size;
        let rgb = image
            .pixels
            .iter()
            .flat_map(|pixel| {
                let [r, g, b, _] = pixel.to_array();
                [r, g, b]
            })
            .collect();
        let frame = Frame::from_rgb(width as u32, height as u32, rgb);
        let path_text = path.display().to_string();
        match vcb_io::write_frame(&path, &frame, vcb_io::Format::Png) {
            Ok(()) => tracing::info!(name: "app.screenshot.done", path = path_text, "saved"),
            Err(error) => tracing::error!(name: "app.screenshot.failed", %error, "failed"),
        }
        closer.send_viewport_cmd(ViewportCommand::Close);
        closer.request_repaint();
    });
    ctx.request_repaint();
}

/// The file stem of `path`, or its whole name.
fn stem(path: &Path) -> String {
    path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    )
}

/// A byte count in kB or MB.
fn file_size(bytes: u64) -> String {
    let kb = bytes as f64 / 1e3;
    if kb < 1e3 {
        format!("{kb:.0} kB")
    } else {
        format!("{:.1} MB", kb / 1e3)
    }
}
