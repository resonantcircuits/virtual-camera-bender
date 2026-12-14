//! `vcb roll`: random presets from the roller, written as ordinary preset files.
//!
//! Each roll is [`vcb_core::random`]'s: a new camera from a seed within a severity band,
//! or, with `--from`, an existing preset with one family or one section rebuilt. With
//! `--hands` a roll also takes the bender's hands for a video, a `[drift]` section from
//! the same seed and band ([`random::roll_drift`]); with `--from` and no part named it
//! rolls the hands alone. The file is named after the camera's rolled name, carries its
//! description, and loads in every other command.

use std::collections::BTreeSet;
use std::fmt::{self, Display, Formatter};
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use clap::Args;
use vcb_core::random::{self, Band, Family, Scope, Section};
use vcb_core::{Camera, Preset, noise};

use crate::{CameraDir, load_camera, load_preset};

/// Largest seed drawn from the clock; six digits are easy to note down and type again.
const MAX_CLOCK_SEED: u64 = 999_999;

/// Most files one stem may take in an output directory before the run gives up.
///
/// A suffix `-2`, `-3` and so on keeps a new roll from overwriting a different preset
/// of the same name; past this many the directory is taken to be full of them.
const MAX_SUFFIX: u32 = 1000;

#[derive(Debug, Args)]
pub(crate) struct RollArgs {
    /// Directory the preset files are written to; created if it does not exist.
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// What a new camera's roll covers: all, or one family (optics, sensor, readout, afe,
    /// bus, clock, power, memory, processor). With --from, the family to re-roll.
    #[arg(long, value_name = "FAMILY", default_value = "all")]
    family: Coverage,
    /// How badly a roll bends the camera: gentle, broken, wrecked or explore (any).
    #[arg(long, value_name = "BAND", default_value = "explore")]
    severity: Band,
    /// Seed of the first roll; each further roll takes the next seed. Without it a seed
    /// is drawn from the clock and printed.
    #[arg(long)]
    seed: Option<u64>,
    /// Number of rolls, one preset file each.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    count: u32,
    /// Camera to roll for, read from `<camera-dir>/<name>.toml`.
    #[arg(long, default_value = "a520", conflicts_with = "from")]
    camera: String,
    #[command(flatten)]
    cameras: CameraDir,
    /// Preset to re-roll part of, with --family or --section; its other sections and its
    /// noise seed stay as they are.
    #[arg(long, value_name = "PRESET")]
    from: Option<PathBuf>,
    /// With --from, the one section to re-roll: bus, clocks, afe, optics, sensor, rail,
    /// clock, memory, reset, serial, leak or processor.
    #[arg(
        long,
        value_name = "SECTION",
        requires = "from",
        conflicts_with = "family"
    )]
    section: Option<Section>,
    /// Also roll the bender's hands for a video, a `[drift]` section from the same seed
    /// and band; with --from and neither --family nor --section, roll the hands alone.
    #[arg(long)]
    hands: bool,
}

/// What a roll covers: the whole camera or one family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Coverage {
    /// Every family, from an archetype.
    All,
    /// One family's sections.
    Family(Family),
}

impl FromStr for Coverage {
    type Err = vcb_core::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "all" {
            Ok(Self::All)
        } else {
            s.parse().map(Self::Family)
        }
    }
}

impl Display for Coverage {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::All => f.write_str("all"),
            Self::Family(family) => family.fmt(f),
        }
    }
}

/// What one run rolls.
enum Job {
    /// New cameras for `camera` covering `scope`.
    New { camera: String, scope: Scope },
    /// `family` of the preset at `path` rebuilt.
    Family {
        path: PathBuf,
        preset: Box<Preset>,
        family: Family,
    },
    /// `section` of the preset at `path` rebuilt.
    Section {
        path: PathBuf,
        preset: Box<Preset>,
        section: Section,
    },
    /// The hands of the preset at `path` rolled anew, everything else kept.
    Hands { path: PathBuf, preset: Box<Preset> },
}

impl Job {
    /// Reads what `args` asks for, loading and checking the `--from` preset.
    fn new(args: &RollArgs) -> Result<Self> {
        let Some(path) = &args.from else {
            let scope = match args.family {
                Coverage::All => Scope::All,
                Coverage::Family(family) => Scope::Family(family),
            };
            return Ok(Self::New {
                camera: args.camera.clone(),
                scope,
            });
        };
        let preset = load_preset(path)?;
        preset
            .validate()
            .with_context(|| format!("preset {} is invalid", path.display()))?;
        let preset = Box::new(preset);
        match (args.section, args.family) {
            (Some(section), _) => Ok(Self::Section {
                path: path.clone(),
                preset,
                section,
            }),
            (None, Coverage::Family(family)) => Ok(Self::Family {
                path: path.clone(),
                preset,
                family,
            }),
            (None, Coverage::All) if args.hands => Ok(Self::Hands {
                path: path.clone(),
                preset,
            }),
            (None, Coverage::All) => bail!(
                "--from re-rolls part of a preset: name the family with --family, the \
                 section with --section or the hands with --hands"
            ),
        }
    }

    /// The camera the rolls are for.
    fn camera(&self) -> &str {
        match self {
            Self::New { camera, .. } => camera,
            Self::Family { preset, .. }
            | Self::Section { preset, .. }
            | Self::Hands { preset, .. } => &preset.camera,
        }
    }

    /// Rolls the preset of `seed` within `band`, with its description, and with `hands` its drift.
    fn roll(&self, camera: &Camera, seed: u64, band: Band, hands: bool) -> Preset {
        let mut rolled = self.roll_part(camera, seed, band);
        if hands {
            rolled.drift = Some(random::roll_drift(seed, band));
        }
        rolled
    }

    /// Rolls the part of the preset the job names, without the hands.
    fn roll_part(&self, camera: &Camera, seed: u64, band: Band) -> Preset {
        match self {
            Self::New { scope, .. } => random::roll(camera, seed, *scope, band),
            Self::Hands { preset, .. } => preset.as_ref().clone(),
            Self::Family {
                path,
                preset,
                family,
            } => {
                let rolled = random::roll_family(preset, camera, *family, band, seed);
                described(rolled, path)
            }
            Self::Section {
                path,
                preset,
                section,
            } => {
                let rolled = random::roll_section(preset, camera, *section, band, seed);
                described(rolled, path)
            }
        }
    }

    /// The file stem of the preset rolled from `seed`.
    ///
    /// A new camera takes its rolled name's stem, `a520-dusty-box-41`; a re-roll the
    /// source's stem with the part and the seed, `a520-hpf-rail-42`, so the source file
    /// is never overwritten.
    fn stem(&self, preset: &Preset, seed: u64) -> String {
        let source_stem = |path: &Path| {
            path.file_stem().map_or_else(
                || "preset".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            )
        };
        match self {
            Self::New { .. } => random::file_stem(preset)
                .unwrap_or_else(|| format!("{}-roll-{seed}", preset.camera)),
            Self::Family { path, family, .. } => format!("{}-{family}-{seed}", source_stem(path)),
            Self::Section { path, section, .. } => {
                format!("{}-{section}-{seed}", source_stem(path))
            }
            Self::Hands { path, .. } => format!("{}-hands-{seed}", source_stem(path)),
        }
    }

    /// The command that repeats the roll of `seed`, for the file's header.
    fn command(&self, args: &RollArgs, seed: u64) -> String {
        let band = args.severity;
        let hands = if args.hands { " --hands" } else { "" };
        let part = match self {
            Self::New { camera, .. } => format!(
                "vcb roll --camera {camera} --family {} --severity {band} --seed {seed}",
                args.family
            ),
            Self::Family { path, family, .. } => format!(
                "vcb roll --from {} --family {family} --severity {band} --seed {seed}",
                path.display()
            ),
            Self::Section { path, section, .. } => format!(
                "vcb roll --from {} --section {section} --severity {band} --seed {seed}",
                path.display()
            ),
            Self::Hands { path, .. } => format!(
                "vcb roll --from {} --severity {band} --seed {seed}",
                path.display()
            ),
        };
        format!("{part}{hands}")
    }
}

/// Returns `preset` with a description of what it now holds, under its name.
///
/// A family or section roll leaves the description alone, so it would still describe
/// the old sections. The name is the source's rolled name, or else its file stem.
fn described(mut preset: Preset, source: &Path) -> Preset {
    let name = random::name(&preset).map_or_else(
        || {
            source.file_stem().map_or_else(
                || "Re-rolled".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            )
        },
        str::to_owned,
    );
    preset.description = Some(random::describe(&preset, &name));
    preset
}

/// Rolls the presets `args` asks for and writes one file each.
pub(crate) fn run(args: &RollArgs) -> Result<()> {
    let job = Job::new(args)?;
    let camera = load_camera(&args.cameras.camera_dir, job.camera())?;
    camera
        .validate()
        .with_context(|| format!("camera \"{}\" is invalid", job.camera()))?;
    fs::create_dir_all(&args.out)
        .with_context(|| format!("cannot create the output directory {}", args.out.display()))?;
    let first = if let Some(seed) = args.seed {
        println!("seed {seed}");
        seed
    } else {
        let seed = clock_seed();
        println!("seed {seed} (from the clock; repeat this run with --seed {seed})");
        seed
    };
    let mut taken = BTreeSet::new();
    for index in 0..u64::from(args.count) {
        let seed = first.wrapping_add(index);
        let preset = job.roll(&camera, seed, args.severity, args.hands);
        preset
            .validate()
            .with_context(|| format!("the roll of seed {seed} is invalid"))?;
        let text = format!(
            "# Rolled by the virtual camera bender: {}\n{}",
            job.command(args, seed),
            toml::to_string(&preset).context("cannot write the rolled preset as TOML")?
        );
        let path = free_path(&args.out, &job.stem(&preset, seed), &text, &mut taken)?;
        fs::write(&path, &text).with_context(|| format!("cannot write {}", path.display()))?;
        let bends = preset.bend.sections();
        let bends = if bends.is_empty() {
            "none".to_owned()
        } else {
            bends.join(",")
        };
        let description = preset.description.as_deref().unwrap_or_default();
        let hands = preset
            .drift
            .map(|drift| format!(" hands={:?}", crate::drift_summary(&drift)))
            .unwrap_or_default();
        println!(
            "{} seed={seed} bends={bends}{hands} description={description:?}",
            path.display()
        );
    }
    Ok(())
}

/// Returns the path for `stem` in `dir` that this run has not used and that holds no other preset.
///
/// A file of the same name that already holds `text` is the same roll and is written
/// again; one that holds something else is kept, and the stem takes a suffix.
fn free_path(dir: &Path, stem: &str, text: &str, taken: &mut BTreeSet<PathBuf>) -> Result<PathBuf> {
    for suffix in 1..=MAX_SUFFIX {
        let name = if suffix == 1 {
            format!("{stem}.toml")
        } else {
            format!("{stem}-{suffix}.toml")
        };
        let path = dir.join(name);
        if taken.contains(&path) {
            continue;
        }
        let free = match fs::read_to_string(&path) {
            Ok(existing) => existing == text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", path.display()));
            }
        };
        if free {
            taken.insert(path.clone());
            return Ok(path);
        }
    }
    bail!(
        "{} already holds {MAX_SUFFIX} presets named {stem}; choose another --out",
        dir.display()
    )
}

/// Draws a seed from 1 to [`MAX_CLOCK_SEED`] from the system clock.
fn clock_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64);
    noise::stage_seed(nanos, noise::salt("vcb.roll.clock")) % MAX_CLOCK_SEED + 1
}
