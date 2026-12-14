//! `vcb`, the command line of the virtual camera bender.
//!
//! - `vcb render <input> <output> --preset <file>` renders one image through a preset.
//! - `vcb render-video <input> <output> --preset <file>` renders a video through one
//!   stateful simulator, so analog state carries from frame to frame, and the preset's
//!   `[drift]` moves its knobs from frame to frame; `render` takes a still, the preset
//!   itself.
//! - `vcb sheet <output> --input <image> --preset <file>...` renders an image through
//!   several presets and tiles the results, with optional reference images, into one
//!   contact sheet.
//! - `vcb inspect --preset <file>` prints the derived readout timing and sensor size.
//! - `vcb presets` lists the presets in a directory, each with its camera, readout,
//!   bends and description.
//! - `vcb roll --out <dir>` rolls random presets (`vcb_core::random`) and writes one
//!   preset file each, named after the rolled camera; with `--from <preset>` it re-rolls
//!   one family or section of an existing preset.
//!
//! `render`, `render-video`, `sheet` and `inspect` take the same preset overrides:
//! `--mode`, `--resolution`, `--long-edge <px>` (a match-input sensor at most that
//! long, switching to match-input), `--jpeg` (the camera's quality setting) and
//! `--seed`.
//!
//! Camera files are looked up as `<camera-dir>/<name>.toml`, where the directory is
//! `--camera-dir`, else `$VCB_CAMERAS`, else `cameras/`. Video needs `ffmpeg` and
//! `ffprobe`, found through `$VCB_FFMPEG` and `$VCB_FFPROBE`, else `PATH`. Logging goes
//! to stderr and is controlled by `RUST_LOG`.

mod render_video;
mod roll;
mod sheet;

use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use tracing_subscriber::EnvFilter;
use vcb_core::codec::Quality;
use vcb_core::preset::{Drift, Mode, Readout, Resolution};
use vcb_core::{Camera, Preset, Simulator, Timing};
use vcb_io::Format;

use crate::render_video::RenderVideoArgs;
use crate::roll::RollArgs;
use crate::sheet::SheetArgs;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Simulate a circuit-bent early-2000s CCD compact camera.
#[derive(Debug, Parser)]
#[command(name = "vcb", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Render an image through a preset.
    Render(RenderArgs),
    /// Render a video through a preset, carrying the camera's analog state across frames.
    RenderVideo(RenderVideoArgs),
    /// Render an image through several presets into one contact sheet.
    Sheet(SheetArgs),
    /// Print the derived readout timing of a preset.
    Inspect(InspectArgs),
    /// List the presets in a directory.
    Presets(PresetsArgs),
    /// Roll random presets and write them as preset files.
    Roll(RollArgs),
}

#[derive(Debug, Args)]
struct CameraDir {
    /// Directory holding the camera files, `<name>.toml`.
    #[arg(long, env = "VCB_CAMERAS", default_value = "cameras")]
    camera_dir: PathBuf,
}

/// Command-line replacements for preset values.
#[derive(Debug, Args)]
struct Overrides {
    /// Override the preset's readout mode: still or movie.
    #[arg(long)]
    mode: Option<Mode>,
    /// Override the preset's sensor resolution: match-input or native, which drops the
    /// preset's long edge.
    #[arg(long)]
    resolution: Option<Resolution>,
    /// Limit the match-input sensor's long side to this many pixels (16 to 8192); implies
    /// --resolution match-input.
    #[arg(
        long,
        value_name = "PIXELS",
        value_parser = clap::value_parser!(u32).range(
            i64::from(Readout::MIN_LONG_EDGE)..=i64::from(Readout::MAX_LONG_EDGE)
        )
    )]
    long_edge: Option<u32>,
    /// Override the JPEG quality the camera writes: superfine, fine or normal.
    #[arg(long, value_name = "QUALITY")]
    jpeg: Option<Quality>,
    /// Override the preset's noise seed, an unsigned integer.
    #[arg(long)]
    seed: Option<u64>,
}

impl Overrides {
    /// Loads the preset at `path` and applies the overrides.
    ///
    /// A long edge switches the preset to match-input resolution unless `--resolution`
    /// says otherwise, in which case the preset's validation rejects the pair; a
    /// native resolution alone drops the preset's long edge, which it cannot use.
    fn preset(&self, path: &Path) -> Result<Preset> {
        let mut preset = load_preset(path)?;
        if let Some(mode) = self.mode {
            preset.readout.mode = mode;
        }
        if let Some(resolution) = self.resolution {
            preset.readout.resolution = resolution;
            if resolution == Resolution::Native {
                preset.readout.long_edge = None;
            }
        }
        if let Some(long_edge) = self.long_edge {
            preset.readout.long_edge = Some(long_edge);
            if self.resolution.is_none() {
                preset.readout.resolution = Resolution::MatchInput;
            }
        }
        if let Some(jpeg) = self.jpeg {
            preset.readout.jpeg = Some(jpeg);
        }
        if let Some(seed) = self.seed {
            preset.seed = seed;
        }
        Ok(preset)
    }
}

#[derive(Debug, Args)]
struct RenderArgs {
    /// Input image (JPEG or PNG).
    input: PathBuf,
    /// Output image; the extension picks PNG or JPEG.
    output: PathBuf,
    /// Preset file.
    #[arg(long)]
    preset: PathBuf,
    #[command(flatten)]
    cameras: CameraDir,
    #[command(flatten)]
    overrides: Overrides,
    /// Frame index within a sequence; selects the temporal noise.
    #[arg(long, default_value_t = 0)]
    frame: u64,
}

#[derive(Debug, Args)]
struct InspectArgs {
    /// Preset file.
    #[arg(long)]
    preset: PathBuf,
    #[command(flatten)]
    cameras: CameraDir,
    #[command(flatten)]
    overrides: Overrides,
    /// Image whose size the sensor matches; defaults to the camera's native size.
    #[arg(long, conflicts_with_all = ["width", "height"])]
    input: Option<PathBuf>,
    /// Video whose upright frame size the sensor matches, instead of an image.
    #[arg(long, conflicts_with_all = ["input", "width", "height"])]
    video: Option<PathBuf>,
    /// Input width in pixels, together with --height.
    #[arg(long, requires = "height")]
    width: Option<u32>,
    /// Input height in pixels, together with --width.
    #[arg(long, requires = "width")]
    height: Option<u32>,
}

#[derive(Debug, Args)]
struct PresetsArgs {
    /// Directory holding the preset files.
    #[arg(long, default_value = "presets")]
    dir: PathBuf,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Render(args) => render(&args),
        Command::RenderVideo(args) => render_video::run(&args),
        Command::Sheet(args) => sheet::run(&args),
        Command::Inspect(args) => inspect(&args),
        Command::Presets(args) => list_presets(&args),
        Command::Roll(args) => roll::run(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn render(args: &RenderArgs) -> Result<()> {
    let started = Instant::now();
    let preset = args.overrides.preset(&args.preset)?;
    let camera = load_camera(&args.cameras.camera_dir, &preset.camera)?;
    let format = output_format(&args.output)?;

    let scene = vcb_io::read_image(&args.input)?;
    let mut simulator = Simulator::builder((camera, preset))
        .input_size(scene.width(), scene.height())
        .build()
        .context("cannot build the simulator")?;
    if simulator
        .preset()
        .drift
        .is_some_and(|drift| !drift.is_inert())
    {
        eprintln!(
            "note: a still is the preset itself; its [drift] moves the knobs in render-video"
        );
    }
    let mode = simulator.timing().mode;
    let frame = simulator.frame(&scene, args.frame);
    vcb_io::write_frame(&args.output, frame, format)?;
    println!(
        "{} {}x{} {mode} {} ms",
        args.output.display(),
        frame.width(),
        frame.height(),
        started.elapsed().as_millis()
    );
    Ok(())
}

fn inspect(args: &InspectArgs) -> Result<()> {
    let preset = args.overrides.preset(&args.preset)?;
    let camera = load_camera(&args.cameras.camera_dir, &preset.camera)?;
    camera
        .validate()
        .with_context(|| format!("camera \"{}\" is invalid", preset.camera))?;
    let mut video = None;
    let (width, height) = match (&args.input, &args.video, args.width, args.height) {
        (Some(input), _, _, _) => {
            let probe = vcb_io::probe_image(input)?;
            (probe.width, probe.height)
        }
        (None, Some(path), _, _) => {
            let info = vcb_io::video::probe_video(path)?;
            video = Some(info);
            (info.width, info.height)
        }
        (None, None, Some(width), Some(height)) => (width, height),
        _ => (camera.sensor.native_width, camera.sensor.native_height),
    };
    let timing = Timing::derive(&camera, &preset, width, height)?;
    println!("preset        {}", args.preset.display());
    println!(
        "camera        {} {} ({})",
        camera.info.maker, camera.info.model, camera.info.name
    );
    if let Some(info) = video {
        println!("video         {info}");
    }
    println!("input         {width} x {height} px");
    println!("{timing}");
    if let Some(drift) = &preset.drift {
        println!("drift         {}", drift_summary(drift));
    }
    if let Some(inject) = preset.bend.afe.as_ref().and_then(|afe| afe.inject.as_ref()) {
        println!(
            "injection     {:?} at {} Hz: {:.3} lines, {:.1} pixel periods per cycle",
            inject.wave,
            inject.freq_hz,
            timing.lines_per_cycle(inject.freq_hz),
            timing.samples_per_cycle(inject.freq_hz)
        );
    }
    Ok(())
}

fn list_presets(args: &PresetsArgs) -> Result<()> {
    let entries = fs::read_dir(&args.dir)
        .with_context(|| format!("cannot list presets in {}", args.dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .with_context(|| format!("cannot list presets in {}", args.dir.display()))?
            .path();
        if path
            .extension()
            .is_some_and(|extension| extension == "toml")
        {
            paths.push(path);
        }
    }
    paths.sort();
    for path in paths {
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        match load_preset(&path) {
            Ok(preset) => {
                let bends = preset.bend.sections();
                let bends = if bends.is_empty() {
                    "none".to_owned()
                } else {
                    bends.join(",")
                };
                // The description goes last, quoted, so the fields before it parse as they did.
                let description = preset
                    .description
                    .as_ref()
                    .map(|text| format!(" description={text:?}"))
                    .unwrap_or_default();
                println!(
                    "{name:<24} camera={} mode={} resolution={} bends={bends}{description}",
                    preset.camera, preset.readout.mode, preset.readout.resolution
                );
            }
            Err(error) => println!("{name:<24} invalid: {error:#}"),
        }
    }
    Ok(())
}

/// Says in words how the hands of a `[drift]` section move the knobs during a video.
fn drift_summary(drift: &Drift) -> String {
    if drift.is_inert() {
        return "the knobs hold still".to_owned();
    }
    let wander = if drift.wander_frac > 0.0 {
        format!(
            "the knobs wander {} % of their span, a new heading every {} s",
            short(drift.wander_frac * 100.0),
            short(1.0 / drift.speed_hz)
        )
    } else {
        "the knobs hold still".to_owned()
    };
    let jogs = if drift.jog_hz > 0.0 {
        format!("a jog every {} s on average", short(1.0 / drift.jog_hz))
    } else {
        "no jogs".to_owned()
    };
    format!("{wander}; {jogs}")
}

/// Writes `value` with at most two decimals, without trailing zeros.
fn short(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Chooses the image format of an output path from its extension.
fn output_format(path: &Path) -> Result<Format> {
    Format::from_path(path).with_context(|| {
        format!(
            "cannot tell the output format of {}; use .png, .jpg or .jpeg",
            path.display()
        )
    })
}

fn load_preset(path: &Path) -> Result<Preset> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("cannot read preset {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("cannot parse preset {}", path.display()))
}

fn load_camera(dir: &Path, name: &str) -> Result<Camera> {
    if name.is_empty() || name.contains(['/', '\\']) || name.starts_with('.') {
        bail!("camera name \"{name}\" is not a file name");
    }
    let path = dir.join(format!("{name}.toml"));
    let text = fs::read_to_string(&path).with_context(|| {
        format!(
            "cannot read camera \"{name}\" from {}; set --camera-dir or VCB_CAMERAS",
            path.display()
        )
    })?;
    toml::from_str(&text).with_context(|| format!("cannot parse camera {}", path.display()))
}
