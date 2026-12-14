//! The roller: seeded, coherent random presets under one latent severity.
//!
//! A roll is a bender's session: a coherent set of circuits patched into the camera,
//! each with physical values drawn from its knob's range, as an ordinary [`Preset`]
//! that serialises, reloads and validates like a hand-written one. Everything follows
//! from a roll seed through the crate's own hashing and PCG streams ([`noise`]), with
//! transcendental maths from [`math`], so the same seed, scope and band give the same
//! preset on every platform.
//!
//! # The model
//!
//! **Severity.** A roll draws one latent severity `u` in its [`Band`]: gentle (0.06 to
//! 0.22), broken (0.38 to 0.66), wrecked (0.78 to 1) or explore (0 to 1). Every value
//! in the roll follows it: a numeric field takes the value at `u`, jittered, along its
//! range's curve from the clean end to the destroyed end ([`Number::at`]), so a gentle
//! camera never pairs a weak headline with a full-strength secondary fault. Discrete
//! settings are drawn with weights that move from their clean to their destroyed
//! values, and the number of pins, faults and parts a section takes grows with `u`.
//! Draws are fresh, never cumulative, so repeated rolls wander instead of ratcheting.
//!
//! **Ranges.** [`Ranges`] holds a [`Range`] for every field the roller reaches, keyed
//! by its path in the preset file (`bend.rail.load_ma`): the knob's bounds and scale,
//! the clean and destroyed ends, the default and the unit, or the settings with their
//! weights. A roll never leaves a range, and the app's knobs read the same table.
//! Each range also says how the bender's hands move its field during a video under
//! the preset's `[drift]` ([`Motion`], see [`drift`](crate::drift)), and
//! [`Ranges::drift`] holds the ranges of the `[drift]` section itself, which
//! [`roll_drift`] rolls for a video.
//!
//! **Sections and families.** The roller works in [`Section`]s, the preset's bend
//! sections plus the processor's settings, grouped into [`Family`]s by the stage of
//! the camera they change. A family roll rebuilds its own sections and leaves every
//! other section and the preset's seed byte for byte; a section roll rebuilds one.
//! The circuit sections between the sensor and the processor compound in the raw
//! domain, so a roll caps how many of them it patches in by severity, three at most.
//!
//! **Archetypes.** A roll of the whole camera picks an archetype, a coherent story of
//! what the bender did (the solder bridge, the dying battery, the heat gun, ribbon
//! damage, the reclock, the open body, the card rot, interference, the knock, the
//! firmware), rolls its sections with the parts the story needs, and at higher
//! severity mixes in a second story and guest sections.
//!
//! **Names.** A rolled preset's description starts with a two-word camera name drawn
//! from seeded word lists and continues with one line composed from the sections it
//! holds, in a photographer's words and naming each part once: `"Shorted Pocket-07: a
//! sagging supply rail with 12 Hz ripple and load spikes and a memory chip at 121 °C."`
//! The preset schema has no name field and a preset file's name is
//! its stem, so the name lives in the description, where the gallery and `vcb presets`
//! show it and where it travels with the file; [`name`] reads it back and
//! [`file_stem`] makes a file name of it.
//!
//! # Examples
//!
//! ```
//! use vcb_core::Camera;
//! use vcb_core::random::{self, Band, Scope, Section};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
//! let camera: Camera = toml::from_str(&std::fs::read_to_string(format!("{root}/cameras/a520.toml"))?)?;
//!
//! // A new camera: the same seed, scope and band give the same preset.
//! let preset = random::roll(&camera, 42, Scope::All, Band::Broken);
//! assert_eq!(preset, random::roll(&camera, 42, Scope::All, Band::Broken));
//! preset.validate()?;
//! assert!(random::name(&preset).is_some());
//!
//! // Re-roll the supply rail only: every other byte, the seed included, stays.
//! let next = random::roll_section(&preset, &camera, Section::Rail, Band::Gentle, 7);
//! assert_eq!(next.bend.bus, preset.bend.bus);
//! assert_eq!(next.seed, preset.seed);
//! assert!(next.bend.rail.is_some());
//!
//! // Take the rail out again.
//! let bare = random::clear(&next, Section::Rail);
//! assert!(bare.bend.rail.is_none());
//! # Ok(())
//! # }
//! ```
//!
//! [`noise`]: crate::noise
//! [`math`]: crate::math

mod archetype;
mod draw;
mod hands;
mod naming;
mod range;
mod sections;
mod table;
mod tuning;

use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

use crate::preset::Drift;
use crate::{Camera, Error, Preset};

#[doc(inline)]
pub use naming::{describe, file_stem, name};
#[doc(inline)]
pub use range::{Choice, Choices, Kind, Motion, Number, Range, Scale, Switch};
#[doc(inline)]
pub use table::{DriftRanges, Ranges};

/// How badly a roll bends the camera: the span its latent severity is drawn from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Band {
    /// A photograph with something wrong with it: severity 0.06 to 0.22.
    Gentle,
    /// Strong damage over a scene that still reads: severity 0.38 to 0.66.
    #[default]
    Broken,
    /// Destruction that still shows there was a scene: severity 0.78 to 1.
    Wrecked,
    /// Any of them: severity 0 to 1.
    Explore,
}

impl Band {
    /// Every band, from the gentlest to the unbounded.
    pub const ALL: [Self; 4] = [Self::Gentle, Self::Broken, Self::Wrecked, Self::Explore];

    /// The band's name, as the command line writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Gentle => "gentle",
            Self::Broken => "broken",
            Self::Wrecked => "wrecked",
            Self::Explore => "explore",
        }
    }

    /// The span `[low, high]` the band's latent severity is drawn from.
    #[must_use]
    pub fn span(self) -> [f64; 2] {
        tuning::band(self).span
    }
}

impl Display for Band {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Band {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|band| band.name() == s)
            .ok_or_else(|| {
                Error::config(format!(
                    "severity must be \"gentle\", \"broken\", \"wrecked\" or \"explore\", got \"{s}\""
                ))
            })
    }
}

/// A group of sections that change one stage of the camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// The IR-cut filter, the lens and the light leak.
    Optics,
    /// The sensor's exposure, heat, substrate bias and defects.
    Sensor,
    /// The CCD's transfer clocks.
    Readout,
    /// The analog front end: injection, gain modulation, CDS skew, the reset gate, the serial link.
    Afe,
    /// The bend circuit on the data bus.
    Bus,
    /// The timing generator's replacement oscillator.
    Clock,
    /// The supply rail.
    Power,
    /// The frame-buffer SDRAM: address and data pins, heat, the compressed buffer.
    Memory,
    /// The processor: white balance, exposure mode, tone, mosaic phase, JPEG quality.
    Processor,
}

impl Family {
    /// Every family, in signal order.
    pub const ALL: [Self; 9] = [
        Self::Optics,
        Self::Sensor,
        Self::Readout,
        Self::Afe,
        Self::Bus,
        Self::Clock,
        Self::Power,
        Self::Memory,
        Self::Processor,
    ];

    /// The family's name, as the command line writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Optics => "optics",
            Self::Sensor => "sensor",
            Self::Readout => "readout",
            Self::Afe => "afe",
            Self::Bus => "bus",
            Self::Clock => "clock",
            Self::Power => "power",
            Self::Memory => "memory",
            Self::Processor => "processor",
        }
    }

    /// The sections of the family.
    #[must_use]
    pub fn sections(self) -> &'static [Section] {
        match self {
            Self::Optics => &[Section::Optics, Section::Leak],
            Self::Sensor => &[Section::Sensor],
            Self::Readout => &[Section::Clocks],
            Self::Afe => &[Section::Afe, Section::Reset, Section::Serial],
            Self::Bus => &[Section::Bus],
            Self::Clock => &[Section::Clock],
            Self::Power => &[Section::Rail],
            Self::Memory => &[Section::Memory],
            Self::Processor => &[Section::Processor],
        }
    }
}

impl Display for Family {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Family {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|family| family.name() == s)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::ALL.iter().map(|family| family.name()).collect();
                Error::config(format!(
                    "family must be one of {}, got \"{s}\"",
                    names.join(", ")
                ))
            })
    }
}

/// A part of a preset the roller rebuilds as a whole.
///
/// Each bend section of the preset is one, named as the file writes it after `bend.`.
/// Two take more: [`Sensor`](Self::Sensor) holds `[bend.sensor]` and the `[sensor]`
/// exposure, since the bloom of a lowered substrate bias needs a long exposure and
/// the app's sensor panel shows both; [`Processor`](Self::Processor) holds `[isp]`
/// and `[readout] jpeg`, the settings of the processor's firmware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// `[bend.bus]`: the bend circuit on the ADC data bus.
    Bus,
    /// `[bend.clocks]`: faults on the CCD's transfer clocks.
    Clocks,
    /// `[bend.afe]`: injection, gain modulation and CDS skew in the analog front end.
    Afe,
    /// `[bend.optics]`: the IR-cut filter and the lens.
    Optics,
    /// `[bend.sensor]` and the `[sensor]` exposure: heat, substrate bias, defects.
    Sensor,
    /// `[bend.rail]`: loads and disturbances on the supply rail.
    Rail,
    /// `[bend.clock]`: the timing generator's replacement oscillator.
    Clock,
    /// `[bend.memory]`: faulted SDRAM pins, its heat and the compressed buffer.
    Memory,
    /// `[bend.reset]`: missed and weak reset-gate pulses.
    Reset,
    /// `[bend.serial]`: bit errors on the AFE's serial link.
    Serial,
    /// `[bend.leak]`: light leaking onto the sensor from one edge.
    Leak,
    /// `[isp]` and `[readout] jpeg`: the processor's settings.
    Processor,
}

impl Section {
    /// Every section, in the order of the preset's bend sections, the processor last.
    pub const ALL: [Self; 12] = [
        Self::Bus,
        Self::Clocks,
        Self::Afe,
        Self::Optics,
        Self::Sensor,
        Self::Rail,
        Self::Clock,
        Self::Memory,
        Self::Reset,
        Self::Serial,
        Self::Leak,
        Self::Processor,
    ];

    /// The section's name: the bend section's name after `bend.`, or `processor`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Bus => "bus",
            Self::Clocks => "clocks",
            Self::Afe => "afe",
            Self::Optics => "optics",
            Self::Sensor => "sensor",
            Self::Rail => "rail",
            Self::Clock => "clock",
            Self::Memory => "memory",
            Self::Reset => "reset",
            Self::Serial => "serial",
            Self::Leak => "leak",
            Self::Processor => "processor",
        }
    }

    /// The family the section belongs to.
    #[must_use]
    pub fn family(self) -> Family {
        match self {
            Self::Optics | Self::Leak => Family::Optics,
            Self::Sensor => Family::Sensor,
            Self::Clocks => Family::Readout,
            Self::Afe | Self::Reset | Self::Serial => Family::Afe,
            Self::Bus => Family::Bus,
            Self::Clock => Family::Clock,
            Self::Rail => Family::Power,
            Self::Memory => Family::Memory,
            Self::Processor => Family::Processor,
        }
    }

    /// Whether the section is a circuit that compounds with others in the raw domain.
    ///
    /// The transfer clocks, the analog front end with its reset gate and serial link,
    /// the bus bend, the reclock, the rail and the frame buffer each distort the raw
    /// codes on top of each other, so a roll caps how many it patches in. The optics,
    /// the leak and the sensor change the light and the charge before them, and the
    /// processor develops what they leave.
    #[must_use]
    pub fn compounds(self) -> bool {
        !matches!(
            self,
            Self::Optics | Self::Leak | Self::Sensor | Self::Processor
        )
    }

    /// Whether `preset` sets anything the section holds.
    #[must_use]
    pub fn is_set(self, preset: &Preset) -> bool {
        let bend = &preset.bend;
        match self {
            Self::Bus => bend.bus.is_some(),
            Self::Clocks => bend.clocks.is_some(),
            Self::Afe => bend.afe.is_some(),
            Self::Optics => bend.optics.is_some(),
            Self::Sensor => bend.sensor.is_some() || preset.sensor.is_some(),
            Self::Rail => bend.rail.is_some(),
            Self::Clock => bend.clock.is_some(),
            Self::Memory => bend.memory.is_some(),
            Self::Reset => bend.reset.is_some(),
            Self::Serial => bend.serial.is_some(),
            Self::Leak => bend.leak.is_some(),
            Self::Processor => preset.isp.is_some() || preset.readout.jpeg.is_some(),
        }
    }

    /// Returns `preset` with nothing of the section set: the camera as built there.
    pub(crate) fn clear(self, preset: &mut Preset) {
        let bend = &mut preset.bend;
        match self {
            Self::Bus => bend.bus = None,
            Self::Clocks => bend.clocks = None,
            Self::Afe => bend.afe = None,
            Self::Optics => bend.optics = None,
            Self::Sensor => {
                bend.sensor = None;
                preset.sensor = None;
            }
            Self::Rail => bend.rail = None,
            Self::Clock => bend.clock = None,
            Self::Memory => bend.memory = None,
            Self::Reset => bend.reset = None,
            Self::Serial => bend.serial = None,
            Self::Leak => bend.leak = None,
            Self::Processor => {
                preset.isp = None;
                preset.readout.jpeg = None;
            }
        }
    }
}

impl Display for Section {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Section {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|section| section.name() == s)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::ALL.iter().map(|section| section.name()).collect();
                Error::config(format!(
                    "section must be one of {}, got \"{s}\"",
                    names.join(", ")
                ))
            })
    }
}

/// What a new camera's roll covers: the whole camera or one family.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    /// The whole camera, from an archetype.
    #[default]
    All,
    /// The sections of one family only.
    Family(Family),
}

/// Rolls a new camera: a complete preset for `camera` from `seed` within `band`.
///
/// With [`Scope::All`] the roll picks an archetype and patches in its sections; with
/// [`Scope::Family`] it rolls that family's sections alone. The preset is the
/// camera's still readout at its native resolution, with `seed` as its noise seed and
/// a description that starts with the camera's rolled name. It validates and
/// resolves against `camera`. No more than the band's cap of compounding circuit
/// sections are patched in ([`Section::compounds`]).
///
/// # Examples
///
/// ```
/// use vcb_core::Camera;
/// use vcb_core::random::{self, Band, Family, Scope};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// let camera: Camera = toml::from_str(&std::fs::read_to_string(format!("{root}/cameras/a520.toml"))?)?;
/// let preset = random::roll(&camera, 3, Scope::Family(Family::Power), Band::Gentle);
/// assert!(preset.bend.rail.is_some());
/// assert_eq!(preset.bend.sections(), ["rail"]);
/// assert_eq!(preset.seed, 3);
/// # Ok(())
/// # }
/// ```
#[must_use]
pub fn roll(camera: &Camera, seed: u64, scope: Scope, band: Band) -> Preset {
    archetype::roll(camera, seed, scope, band)
}

/// Returns the archetype a whole-camera roll of `seed` within `band` tells.
///
/// The story [`roll`] with [`Scope::All`] starts from, such as `"the dying battery"`;
/// at higher severity the roll may mix in a second one and guest sections.
///
/// # Examples
///
/// ```
/// use vcb_core::random::{self, Band};
///
/// let story = random::story(42, Band::Broken);
/// assert_eq!(story, random::story(42, Band::Broken));
/// assert!(random::STORIES.contains(&story));
/// ```
#[must_use]
pub fn story(seed: u64, band: Band) -> &'static str {
    archetype::story(seed, band)
}

/// The archetypes a whole-camera roll starts from.
pub const STORIES: [&str; tuning::ARCHETYPES.len()] = {
    let mut names = [""; tuning::ARCHETYPES.len()];
    let mut index = 0;
    while index < names.len() {
        names[index] = tuning::ARCHETYPES[index].name;
        index += 1;
    }
    names
};

/// Rebuilds the sections of `family` in `preset` from `seed` within `band`.
///
/// Every other section, the seed and the description stay byte for byte; call
/// [`describe`] to write a description that names the new sections. The roll takes
/// at least one section of the family, so it can patch in compounding sections past
/// the band's cap when the rest of the preset already holds them. The processor's
/// colour matrix (`[isp] xyz_to_cam`), which no roll sets, stays as the preset writes it.
#[must_use]
pub fn roll_family(
    preset: &Preset,
    camera: &Camera,
    family: Family,
    band: Band,
    seed: u64,
) -> Preset {
    archetype::roll_family(preset, camera, family, band, seed)
}

/// Rebuilds one section of `preset` from `seed` within `band`.
///
/// Every other byte of the preset, its seed and description included, stays, and so
/// does the processor's colour matrix, which no roll sets. The section is rolled
/// whatever the cap, since it was asked for; a section the camera cannot hold (a bus
/// bend on an ADC too narrow for the bend's selector banks) is left absent.
#[must_use]
pub fn roll_section(
    preset: &Preset,
    camera: &Camera,
    section: Section,
    band: Band,
    seed: u64,
) -> Preset {
    archetype::roll_section(preset, camera, section, band, seed)
}

/// Returns `preset` with `section` reset: nothing of it set, the camera as built there.
///
/// # Examples
///
/// ```
/// use vcb_core::Preset;
/// use vcb_core::preset::RailBend;
/// use vcb_core::random::{self, Section};
///
/// let mut preset = Preset::new("a520");
/// preset.bend.rail = Some(RailBend::default());
/// assert!(random::clear(&preset, Section::Rail).bend.rail.is_none());
/// ```
#[must_use]
pub fn clear(preset: &Preset, section: Section) -> Preset {
    let mut preset = preset.clone();
    section.clear(&mut preset);
    preset
}

/// Rolls the bender's hands for a video: a `[drift]` section from `seed` within `band`.
///
/// The hands follow the latent severity a camera rolled with the same seed and band
/// takes. How far the knobs wander (`wander_frac`) and how fast they move (`speed_hz`)
/// grow along their ranges from the clean end to the destroyed end, jittered, as a
/// bend's strength does: a gentle bender's hand rests on a knob, a wrecked one cannot
/// leave the knobs alone, and none moves fast enough to flip a stepping bend every few
/// frames. Jogs are rare, since one turns a bend into another at once: a roll
/// jogs at all with a chance that grows with the severity, and then at most about one
/// jog every seven seconds. Values are rounded to two significant digits, and the
/// section validates. The draws come from a stream of their own, so rolling the hands
/// changes no camera rolled from the same seed.
///
/// # Examples
///
/// ```
/// use vcb_core::random::{self, Band};
///
/// let hands = random::roll_drift(42, Band::Broken);
/// assert_eq!(hands, random::roll_drift(42, Band::Broken));
/// assert!(hands.wander_frac > 0.0);
/// assert!(hands.jog_hz < 1.0);
/// ```
#[must_use]
pub fn roll_drift(seed: u64, band: Band) -> Drift {
    hands::roll(seed, band)
}
