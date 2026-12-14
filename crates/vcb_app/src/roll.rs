//! Rolls: a new camera, one family or one block of the preset, or the bender's hands.
//!
//! A [`Request`] names what to roll, the severity band and the seed; [`roll`] turns it
//! into a preset through [`vcb_core::random`], from the preset under edit. The app
//! applies the result as it applies any preset, keeps the preset it replaced in its
//! [`History`] so that "Back" returns to it, and remembers the last request, so the
//! roll can be repeated with another seed from the same preset ([`Last`]). The lab's
//! candidates in the gallery are rolls made ahead, applied through the same path.
//!
//! A new camera keeps what belongs to the session rather than to the bender's
//! circuits: the readout's mode, resolution, long edge and orientation and the
//! scene's settings; the JPEG quality, the processor's, is rolled. A new camera of one
//! family, which the lab offers, is the core's roll of that family alone on a clean
//! camera and keeps the session as a new camera does. While a video is loaded the app
//! asks a new camera for the bender's hands too ([`Request::hands`]): a `[drift]`
//! rolled with the camera's seed and band ([`random::roll_drift`]); for a still it has
//! none. The hands' own roll ([`Scope::Hands`]) changes `[drift]` alone. A family roll keeps
//! every other section and the seed; a rolled camera's description, which names its
//! sections after its name, is written anew. A block's roll changes the block's fields
//! alone and leaves every other byte of the preset, the description included. Two
//! panels split a section between two blocks (the optics' filter and lens, the
//! sensor's heat and damaged array): the core rolls the whole section and the block
//! takes its own fields from it, trying the next seeds until the roll sets them.

use vcb_core::preset::{OpticsBend, SensorBend};
use vcb_core::random::{self, Band, Family, Scope as Whole, Section};
use vcb_core::{Camera, Preset};

use crate::panels::Block;
use crate::panels::optics::lens_bent;
use crate::panels::sensor::is_damaged;
use crate::presets::Current;

/// Seeds a block's roll tries, from its own on, until the roll sets the block.
///
/// The core picks a section's parts by weight, so a roll of the optics may pull the
/// filter and leave the lens; 64 tries find a lens or a filter in every band.
const BLOCK_TRIES: u64 = 64;

/// How many presets "Back" can return to.
pub const HISTORY: usize = 64;

/// What a roll covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// A whole new camera: an archetype's sections and a name.
    Camera,
    /// A new camera of one family's sections alone, with a name, as `vcb roll --family` makes.
    FamilyCamera(Family),
    /// One family's sections, the rest kept.
    Family(Family),
    /// One block of the panels, every other byte kept.
    Block(Block),
    /// The bender's hands during a video, `[drift]`, every other byte kept.
    Hands,
}

impl Scope {
    /// What the roll makes, for the status line and hover texts.
    #[must_use]
    pub fn noun(self) -> String {
        match self {
            Self::Camera => "a new camera".to_owned(),
            Self::FamilyCamera(family) => format!("a new camera of the {} family", family.name()),
            Self::Family(family) => format!("the {} family", family.name()),
            Self::Block(block) => block.subject().to_owned(),
            Self::Hands => "the bender's hands".to_owned(),
        }
    }
}

/// A roll to make: what it covers, the severity band and the seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Request {
    /// What the roll covers.
    pub scope: Scope,
    /// The span the roll's latent severity is drawn from.
    pub band: Band,
    /// The roll's seed; the same seed, scope, band and preset give the same result.
    pub seed: u64,
    /// Whether a new camera also takes the bender's hands, `[drift]`, as for a video.
    ///
    /// Only a new camera, of every family or of one, reads it; the app sets it while a
    /// video is loaded.
    pub hands: bool,
}

impl Request {
    /// The request with `seed` instead of its own.
    #[must_use]
    pub fn with_seed(self, seed: u64) -> Self {
        Self { seed, ..self }
    }

    /// Whether the roll makes a new camera, of every family or of one.
    #[must_use]
    pub fn is_camera(&self) -> bool {
        matches!(self.scope, Scope::Camera | Scope::FamilyCamera(_))
    }

    /// A line for the status bar: `"Rolled a new camera with the bender's hands, broken, seed 4211"`.
    #[must_use]
    pub fn summary(&self) -> String {
        let hands = if self.hands && self.is_camera() {
            " with the bender's hands"
        } else {
            ""
        };
        format!(
            "Rolled {}{hands}, {}, seed {}",
            self.scope.noun(),
            self.band,
            self.seed
        )
    }
}

/// Rolls `preset` as `request` asks, for `camera`.
///
/// See the module documentation for what each scope keeps. The result validates and
/// resolves against `camera`. A block the camera cannot hold (a bus bend on an ADC
/// too narrow for its selector banks) comes back as it was.
#[must_use]
pub fn roll(preset: &Preset, camera: &Camera, request: &Request) -> Preset {
    let Request {
        scope,
        band,
        seed,
        hands,
    } = *request;
    match scope {
        Scope::Camera => new_camera(preset, camera, Whole::All, band, seed, hands),
        Scope::FamilyCamera(family) => {
            new_camera(preset, camera, Whole::Family(family), band, seed, hands)
        }
        Scope::Hands => {
            let mut rolled = preset.clone();
            rolled.drift = Some(random::roll_drift(seed, band));
            rolled
        }
        Scope::Family(family) => {
            let mut rolled = random::roll_family(preset, camera, family, band, seed);
            if let Some(name) = random::name(preset) {
                rolled.description = Some(random::describe(&rolled, name));
            }
            rolled
        }
        Scope::Block(block) => roll_block(preset, camera, block, band, seed),
    }
}

/// A new camera covering `whole` from `seed` within `band`, with `preset`'s readout and scene.
///
/// With `hands` it takes the bender's hands rolled from the same seed and band.
fn new_camera(
    preset: &Preset,
    camera: &Camera,
    whole: Whole,
    band: Band,
    seed: u64,
    hands: bool,
) -> Preset {
    let mut rolled = random::roll(camera, seed, whole, band);
    let jpeg = rolled.readout.jpeg;
    rolled.readout = preset.readout;
    rolled.readout.jpeg = jpeg;
    rolled.scene = preset.scene;
    rolled.drift = hands.then(|| random::roll_drift(seed, band));
    rolled
}

/// Rolls `block` of `preset`, its own fields only, trying the next seeds until they are set.
fn roll_block(preset: &Preset, camera: &Camera, block: Block, band: Band, seed: u64) -> Preset {
    for attempt in 0..BLOCK_TRIES {
        let rolled = random::roll_section(
            preset,
            camera,
            block.section(),
            band,
            seed.wrapping_add(attempt),
        );
        let mut next = preset.clone();
        if take(block, &rolled, &mut next) {
            return next;
        }
    }
    preset.clone()
}

/// Copies `block`'s fields from `rolled` into `preset`; returns whether the roll set the block.
fn take(block: Block, rolled: &Preset, preset: &mut Preset) -> bool {
    let bend = &mut preset.bend;
    let from = &rolled.bend;
    match block {
        Block::Filter => {
            let Some(source) = from.optics.filter(|optics| optics.ir_cut_pulled_frac > 0.0) else {
                return false;
            };
            let optics = bend.optics.get_or_insert(OpticsBend {
                lateral_ca_frac: None,
                decentre_frac: [0.0, 0.0],
                ..OpticsBend::default()
            });
            optics.ir_cut_pulled_frac = source.ir_cut_pulled_frac;
            optics.nir_weights = source.nir_weights;
            optics.foliage_nir = source.foliage_nir;
            optics.nir_scale = source.nir_scale;
            true
        }
        Block::Lens => {
            let Some(source) = from.optics.filter(lens_bent) else {
                return false;
            };
            let optics = bend.optics.get_or_insert(OpticsBend {
                ir_cut_pulled_frac: 0.0,
                ..OpticsBend::default()
            });
            optics.lateral_ca_frac = source.lateral_ca_frac;
            optics.decentre_frac = source.decentre_frac;
            true
        }
        Block::SensorBend => {
            let Some(source) = from
                .sensor
                .filter(|sensor| sensor.temperature_c.is_some() || sensor.substrate_v.is_some())
            else {
                return false;
            };
            let sensor = bend.sensor.get_or_insert_with(SensorBend::default);
            sensor.temperature_c = source.temperature_c;
            sensor.substrate_v = source.substrate_v;
            preset.sensor = rolled.sensor;
            true
        }
        Block::Damage => {
            let Some(source) = from.sensor.filter(is_damaged) else {
                return false;
            };
            let sensor = bend.sensor.get_or_insert_with(SensorBend::default);
            *sensor = SensorBend {
                temperature_c: sensor.temperature_c,
                substrate_v: sensor.substrate_v,
                ..source
            };
            true
        }
        _ => {
            let section = block.section();
            *preset = take_section(section, rolled, preset);
            section.is_set(preset)
        }
    }
}

/// `preset` with `section` as `rolled` holds it.
fn take_section(section: Section, rolled: &Preset, preset: &Preset) -> Preset {
    let mut next = preset.clone();
    let (bend, from) = (&mut next.bend, &rolled.bend);
    match section {
        Section::Bus => bend.bus.clone_from(&from.bus),
        Section::Clocks => bend.clocks.clone_from(&from.clocks),
        Section::Afe => bend.afe.clone_from(&from.afe),
        Section::Optics => bend.optics = from.optics,
        Section::Sensor => {
            bend.sensor = from.sensor;
            next.sensor = rolled.sensor;
        }
        Section::Rail => bend.rail = from.rail,
        Section::Clock => bend.clock = from.clock,
        Section::Memory => bend.memory.clone_from(&from.memory),
        Section::Reset => bend.reset = from.reset,
        Section::Serial => bend.serial = from.serial,
        Section::Leak => bend.leak = from.leak,
        Section::Processor => {
            next.isp.clone_from(&rolled.isp);
            next.readout.jpeg = rolled.readout.jpeg;
        }
    }
    next
}

/// The name of a severity band on the Randomize bar and the lab's row.
#[must_use]
pub fn band_title(band: Band) -> &'static str {
    match band {
        Band::Gentle => "Gentle",
        Band::Broken => "Broken",
        Band::Wrecked => "Wrecked",
        Band::Explore => "Explore",
    }
}

/// The name of a family on the Randomize bar and in the lab's family picker.
#[must_use]
pub fn family_title(family: Family) -> &'static str {
    match family {
        Family::Optics => "Optics",
        Family::Sensor => "Sensor",
        Family::Readout => "Readout",
        Family::Afe => "AFE",
        Family::Bus => "Bus",
        Family::Clock => "Clock",
        Family::Power => "Power",
        Family::Memory => "Memory",
        Family::Processor => "Processor",
    }
}

/// The name the preset picker shows for a rolled camera: its file stem, `a520-dusty-box-41`.
#[must_use]
pub fn stem(preset: &Preset, seed: u64) -> String {
    random::file_stem(preset).unwrap_or_else(|| format!("{}-roll-{seed}", preset.camera))
}

/// Draws a seed between 1 and 99 999 that differs from `previous`, as the readout's new seed does.
///
/// Five digits are easy to note down and type back into the Randomize bar.
#[must_use]
pub fn fresh_seed(previous: u64) -> u64 {
    crate::panels::readout::new_seed(previous)
}

/// A preset the user had, with where it came from, for "Back" to return to.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The preset.
    pub preset: Preset,
    /// Its name, file and saved state.
    pub current: Current,
}

/// The presets before the last rolls, resets and preset changes, and those stepped back from.
///
/// [`History::push`] records the preset a change replaces and forgets what "Forward"
/// could return to; [`History::back`] and [`History::forward`] trade the present
/// preset for the one before or after it. At most [`HISTORY`] steps are kept each way.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    back: Vec<Step>,
    forward: Vec<Step>,
}

impl History {
    /// Records `step`, the preset a change is about to replace.
    pub fn push(&mut self, step: Step) {
        if self.back.last() == Some(&step) {
            return;
        }
        self.back.push(step);
        if self.back.len() > HISTORY {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// Returns the step before `now`, keeping `now` for [`History::forward`]; `None` at the start.
    pub fn back(&mut self, now: Step) -> Option<Step> {
        let step = self.back.pop()?;
        self.forward.push(now);
        Some(step)
    }

    /// Returns the step `now` was stepped back from, keeping `now` for [`History::back`].
    pub fn forward(&mut self, now: Step) -> Option<Step> {
        let step = self.forward.pop()?;
        self.back.push(now);
        Some(step)
    }

    /// Whether there is a step to go back to.
    #[must_use]
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    /// Whether there is a step to go forward to.
    #[must_use]
    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// The preset "Back" returns to, if any.
    #[must_use]
    pub fn previous(&self) -> Option<&Step> {
        self.back.last()
    }
}

/// The last roll: its request and the preset it started from, to repeat it with another seed.
#[derive(Debug, Clone, PartialEq)]
pub struct Last {
    /// What was rolled.
    pub request: Request,
    /// The preset the roll started from.
    pub from: Step,
}
