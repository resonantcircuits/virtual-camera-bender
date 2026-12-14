//! Saves the app's window as PNG without a display: `cargo run --release -p vcb_app --example screenshot -- --help`.
//!
//! The window is drawn offscreen on the GPU ([`vcb_app::offscreen`]), so it works with
//! the display asleep or the session locked. Run it from the repository root, where
//! the app finds `cameras/` and `presets/`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use vcb_app::app::{Command, Setup};
use vcb_app::gallery::LabAct;
use vcb_app::offscreen::{self, Shot};
use vcb_app::panels::{Block, PanelId, Target};
use vcb_app::presets;
use vcb_app::roll::Scope;
use vcb_core::random::{Band, Family};

/// The usage text.
const USAGE: &str = "\
usage: screenshot [OPTIONS] OUT.png [FILE]

Runs the app with FILE (an image or a video) in front of the lens, waits for the full
render, and writes the window to OUT.png. The window is drawn offscreen: no display,
window or logged-in session is needed.

options:
  --preset PATH       apply a preset file, as the preset picker does
  --panel NAME        scroll the inspector to a panel: scene, optics, sensor, readout,
                      clocks, afe, bus, clock, processor, jpeg, memory, power, drift
  --block NAME        scroll the inspector to a block's header: filter, lens, sensor,
                      damage, leak, clocks, afe, reset, serial, bus, clock, processor,
                      memory, rail
  --gallery           open the gallery over the viewport
  --lab               open the gallery's lab
  --lab-roll WHAT[:SEED]
                      roll a batch in the lab at the band set: all, or a family's new
                      cameras; the first candidate takes SEED, else a fresh seed
  --keep N            keep the lab's candidate N (from 1, in grid order) in the
                      preset folder; use --presets with a scratch copy
  --discard N         discard the lab's candidate N
  --apply N           apply the lab's candidate N, as a click does
  --frame N           choose frame N of the video (from 0), as the scrubber does
  --hands SEED        roll the bender's hands with SEED, as the drift panel's die does
  --band NAME         the Randomize bar's band: gentle, broken (default), wrecked, explore
  --roll WHAT         roll as the Randomize bar or a dice does: camera, a family (optics,
                      sensor, readout, afe, bus, clock, power, memory, processor) or
                      block:NAME (a block, as --block names them), with a fresh seed
  --seed N            roll the last roll again with seed N, as the bar's seed field
                      does; a new camera if nothing was rolled
  --back              return to the preset before the last roll, as Back does
  --reset NAME        reset a block, as its reset button does
  --pointer X,Y       rest the pointer at X,Y points from the top left (a tooltip shows)
  --size WxH          the window in points (default 1400x900)
  --scale N           pixels per point (default 1; 2 for a Retina display)
  --cameras DIR       the camera folder (default: as the app finds it)
  --presets DIR       the preset folder (default: as the app finds it)
  --timeout SECONDS   how long to wait for the renders (default 180)
  --help              this text";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// The place in the lab's grid of the candidate numbered `text` on the command line, from 1.
fn place(text: &str) -> Result<usize> {
    let number: usize = text.parse().context("a candidate's number")?;
    number
        .checked_sub(1)
        .ok_or_else(|| anyhow!("candidates are numbered from 1"))
}

/// The commands of an option about the lab or the video, `option` with its value `given`.
fn lab_or_video(option: &str, given: &str) -> Result<Vec<Command>> {
    Ok(match option {
        "--lab-roll" => {
            let (what, seed) = match given.split_once(':') {
                Some((what, seed)) => (what, Some(seed.parse().context("--lab-roll's seed")?)),
                None => (given, None),
            };
            let family = if what == "all" {
                None
            } else {
                Some(what.parse::<Family>()?)
            };
            vec![
                Command::Lab(LabAct::Open),
                Command::Lab(LabAct::Roll { family, seed }),
            ]
        }
        "--keep" => vec![Command::Lab(LabAct::Keep(place(given)?))],
        "--discard" => vec![Command::Lab(LabAct::Discard(place(given)?))],
        "--apply" => vec![Command::Lab(LabAct::Apply(place(given)?))],
        "--frame" => vec![Command::Frame(given.parse().context("--frame")?)],
        "--hands" => vec![Command::Hands(given.parse().context("--hands")?)],
        other => bail!("{other} is not an option of the lab or the video"),
    })
}

/// The block called `name` on the command line.
fn block_named(name: &str) -> Result<Block> {
    Block::ALL
        .into_iter()
        .find(|block| block.key() == name)
        .ok_or_else(|| anyhow!("no block called \"{name}\""))
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut shot = Shot::new(Setup {
        path: None,
        camera_dir: presets::camera_dir(),
        presets_dir: presets::presets_dir(),
        screenshot: None,
    });
    let mut positional = Vec::new();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| anyhow!("{name} needs a value"));
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--preset" => shot
                .commands
                .push(Command::Preset(PathBuf::from(value("--preset")?))),
            "--panel" => {
                let name = value("--panel")?;
                let panel = PanelId::ALL
                    .into_iter()
                    .find(|panel| panel.key() == name)
                    .ok_or_else(|| anyhow!("no panel called \"{name}\""))?;
                shot.commands.push(Command::Reveal(Target::Panel(panel)));
            }
            "--block" => {
                let block = block_named(&value("--block")?)?;
                shot.commands.push(Command::Reveal(Target::Block(block)));
            }
            "--gallery" => shot.commands.push(Command::Gallery),
            "--lab" => shot.commands.push(Command::Lab(LabAct::Open)),
            "--lab-roll" | "--keep" | "--discard" | "--apply" | "--frame" | "--hands" => {
                let given = value(&arg)?;
                shot.commands.extend(lab_or_video(&arg, &given)?);
            }
            "--band" => {
                let name = value("--band")?;
                let band: Band = name.parse()?;
                shot.commands.push(Command::Band(band));
            }
            "--roll" => {
                let name = value("--roll")?;
                let scope = if name == "camera" {
                    Scope::Camera
                } else if let Some(block) = name.strip_prefix("block:") {
                    Scope::Block(block_named(block)?)
                } else {
                    Scope::Family(name.parse::<Family>()?)
                };
                shot.commands.push(Command::Roll(scope));
            }
            "--seed" => {
                let seed = value("--seed")?.parse().context("--seed")?;
                shot.commands.push(Command::Reroll(seed));
            }
            "--back" => shot.commands.push(Command::Back),
            "--reset" => {
                let name = value("--reset")?;
                shot.commands.push(Command::Reset(block_named(&name)?));
            }
            "--pointer" => {
                let text = value("--pointer")?;
                let (x, y) = text
                    .split_once(',')
                    .ok_or_else(|| anyhow!("--pointer takes X,Y, got \"{text}\""))?;
                shot.pointer = Some([
                    x.trim().parse().context("--pointer's X")?,
                    y.trim().parse().context("--pointer's Y")?,
                ]);
            }
            "--size" => shot.size = offscreen::parse_size(&value("--size")?)?,
            "--scale" => {
                shot.pixels_per_point = value("--scale")?.parse().context("--scale")?;
            }
            "--cameras" => shot.setup.camera_dir = PathBuf::from(value("--cameras")?),
            "--presets" => shot.setup.presets_dir = PathBuf::from(value("--presets")?),
            "--timeout" => {
                let seconds: f64 = value("--timeout")?.parse().context("--timeout")?;
                shot.timeout = Duration::from_secs_f64(seconds.max(0.0));
            }
            other if other.starts_with("--") => bail!("unknown option {other}\n\n{USAGE}"),
            _ => positional.push(PathBuf::from(arg)),
        }
    }
    let mut positional = positional.into_iter();
    let out = positional
        .next()
        .ok_or_else(|| anyhow!("name the PNG to write\n\n{USAGE}"))?;
    shot.setup.path = positional.next();
    if let Some(extra) = positional.next() {
        bail!("unexpected argument {}", extra.display());
    }
    offscreen::save(&shot, &out)?;
    println!("{}", out.display());
    Ok(())
}
