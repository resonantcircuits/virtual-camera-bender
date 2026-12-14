//! The roller's feel: severity bands, caps, the parts of each section, the archetypes.
//!
//! Every curve and weight of a roll that is not a field's own range lives here as a
//! named constant; the fields' clean and destroyed ends live in the range table
//! (`table.rs`). Stage 23f tunes both by eye. The first values follow the JavaScript
//! roller's (`legacy-js:src/randomize.js`) where it had a counterpart, and the shipped
//! presets and tuning notes where the physical chain differs.

use crate::random::sections::Part;
use crate::random::{Band, Section};

/// A severity band: the span its latent severity is drawn from, and how far jitter reaches.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BandProfile {
    /// The latent severity is uniform in `[span[0], span[1]]`.
    pub span: [f64; 2],
    /// A jittered position along a range's curve is clamped to `[reach[0], reach[1]]`.
    ///
    /// A little wider than the span, the legacy's, so values vary at the band's edges
    /// without leaving its character.
    pub reach: [f64; 2],
}

/// Returns the profile of `band`.
pub(crate) fn band(band: Band) -> BandProfile {
    match band {
        Band::Gentle => BandProfile {
            span: [0.06, 0.22],
            reach: [0.03, 0.25],
        },
        Band::Broken => BandProfile {
            span: [0.38, 0.66],
            reach: [0.3, 0.7],
        },
        Band::Wrecked => BandProfile {
            span: [0.78, 1.0],
            reach: [0.72, 1.0],
        },
        Band::Explore => BandProfile {
            span: [0.0, 1.0],
            reach: [0.0, 1.0],
        },
    }
}

/// Half width of the jitter added to the latent severity for each value, in severity.
///
/// The legacy's 0.1: related values stay correlated, none repeats another exactly.
pub(crate) const JITTER: f64 = 0.1;

/// Half width of the jitter of a count (pins, faults, parts, sections), in severity.
pub(crate) const COUNT_JITTER: f64 = 0.08;

/// Severities below which a roll patches in at most one, then two, compounding sections.
///
/// Three at most above the second, as the legacy found: three circuits compounding in
/// the raw domain already bury most scenes. Gentle rolls take one and broken two; the
/// second step lies within the wrecked band, so only its worse part stacks three.
pub(crate) const COMPOUND_STEPS: [f64; 2] = [0.3, 0.86];

/// Returns how many compounding sections a roll of severity `severity` may patch in.
pub(crate) fn compound_cap(severity: f64) -> usize {
    1 + COMPOUND_STEPS
        .iter()
        .filter(|&&step| severity >= step)
        .count()
}

/// Severities from which a camera's name takes a broken, then a wrecked adjective.
///
/// Between the bands, so the name tells the band a roll came from.
pub(crate) const NAME_STEPS: [f64; 2] = [0.3, 0.72];

/// Sections a roll of the whole camera aims for at severity 0 and at severity 1.
///
/// Gentle rolls take one, now and then two, broken two, wrecked three; an archetype's
/// own sections count, and it keeps them all if the cap allows. Each section at its
/// wrecked end still shows the scene; four of them stacked bury it.
pub(crate) const SECTIONS: [usize; 2] = [1, 3];

/// Severity from which a whole-camera roll may mix in a second archetype.
pub(crate) const MIX_SEVERITY: f64 = 0.5;

/// Chance of mixing in a second archetype at [`MIX_SEVERITY`] and at severity 1.
///
/// A second story's core sections join past the roll's aim for sections; more than
/// one wrecked roll in four with four or five sections buries the scene too often.
pub(crate) const MIX_CHANCE: [f64; 2] = [0.1, 0.25];

/// The parts a section can take, each with its weight at severity 0 and 1, and how many.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SectionParts {
    /// The parts with their weights `(part, clean, destroyed)`.
    pub parts: &'static [(Part, f64, f64)],
    /// Parts a roll takes at severity 0 and at severity 1.
    pub count: [usize; 2],
}

/// Returns the parts of `section`.
pub(crate) fn parts(section: Section) -> SectionParts {
    match section {
        Section::Bus => SectionParts {
            parts: &[(Part::Bridge, 1.0, 1.0)],
            count: [1, 1],
        },
        // The legacy's CCD clock took one to three of its four faults; here one or two of
        // three, so a wrecked readout is not always all three. The transfer loss pinks the
        // frame from a few hundred parts per million, so it is the rarer one.
        Section::Clocks => SectionParts {
            parts: &[
                (Part::TransferLoss, 0.6, 0.7),
                (Part::VerticalFaults, 0.7, 1.0),
                (Part::RegisterGlitches, 1.0, 1.0),
            ],
            count: [1, 2],
        },
        // The legacy's AFE bend took one or two of its three couplings.
        Section::Afe => SectionParts {
            parts: &[
                (Part::Injection, 1.3, 1.0),
                (Part::GainModulation, 0.6, 0.8),
                (Part::CdsLag, 0.8, 1.0),
            ],
            count: [1, 2],
        },
        Section::Optics => SectionParts {
            parts: &[(Part::Infrared, 1.0, 1.0), (Part::Lens, 0.8, 0.8)],
            count: [1, 2],
        },
        Section::Sensor => SectionParts {
            parts: &[
                (Part::Heat, 1.0, 1.0),
                (Part::Bias, 0.6, 0.8),
                (Part::Defects, 0.8, 1.0),
            ],
            count: [1, 2],
        },
        // The sag and the ripple always; spikes join as the severity grows.
        Section::Rail => SectionParts {
            parts: &[
                (Part::Sag, 1.0, 1.0),
                (Part::Ripple, 1.0, 1.0),
                (Part::Spikes, 1.0, 1.0),
            ],
            count: [2, 3],
        },
        Section::Clock => SectionParts {
            parts: &[(Part::Reclock, 1.0, 1.0)],
            count: [1, 1],
        },
        Section::Memory => SectionParts {
            parts: &[
                (Part::AddressPins, 1.0, 1.0),
                (Part::DataPins, 1.0, 0.9),
                (Part::MemoryHeat, 0.6, 0.8),
                (Part::Compressed, 0.3, 0.5),
            ],
            count: [1, 2],
        },
        Section::Reset => SectionParts {
            parts: &[(Part::Drops, 1.0, 1.0), (Part::WeakReset, 0.6, 1.0)],
            count: [1, 2],
        },
        Section::Serial => SectionParts {
            parts: &[(Part::BitErrors, 1.0, 1.0)],
            count: [1, 1],
        },
        Section::Leak => SectionParts {
            parts: &[(Part::Glow, 1.0, 1.0)],
            count: [1, 1],
        },
        Section::Processor => SectionParts {
            parts: &[
                (Part::WhiteBalance, 1.0, 0.8),
                (Part::Exposure, 0.4, 0.4),
                (Part::Tone, 0.8, 0.8),
                (Part::Mosaic, 0.4, 0.8),
                (Part::Jpeg, 0.8, 0.8),
                (Part::Sharpen, 0.3, 0.6),
            ],
            count: [1, 3],
        },
    }
}

/// Parts a section always takes, whatever else it takes.
///
/// The rail's look is its troughs crossing the AFE's lockout: the sag of a weak source
/// under load sets how far below it they reach, the ripple brings them. Ripple alone
/// stays above the lockout (a steady rail shows only through the third of a stop the
/// lockout allows), and spikes need the troughs to reach it.
pub(crate) const ALWAYS: [(Section, Part); 2] =
    [(Section::Rail, Part::Sag), (Section::Rail, Part::Ripple)];

/// Parts that take their section alone.
///
/// A contact under the compressed buffer shows only while the scan is otherwise
/// sound: beside a solid pin fault or a hot chip the scan breaks from its first bytes
/// and the frame develops grey.
pub(crate) const ALONE: [Part; 1] = [Part::Compressed];

/// Weights of a family's sections when a family roll picks among them, `(clean, destroyed)`.
pub(crate) fn section_weight(section: Section) -> [f64; 2] {
    match section {
        // A serial link shows in a still only in the frames whose writes it flips.
        Section::Serial => [0.5, 0.7],
        Section::Reset => [0.8, 1.0],
        _ => [1.0, 1.0],
    }
}

/// Sections of its family a family roll takes at severity 0 and at severity 1, at most all.
pub(crate) const FAMILY_SECTIONS: [usize; 2] = [1, 2];

/// A coherent story of what the bender did: core sections with the parts they need.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Archetype {
    /// What the bender did, for tests and the documentation.
    pub name: &'static str,
    /// Relative chance of the story.
    pub weight: f64,
    /// The story's sections with the parts each must take, in order of importance.
    pub core: &'static [(Section, &'static [Part])],
    /// Whether the core's order is shuffled before the cap trims it.
    pub shuffle: bool,
    /// Sections that fit the story, tried first when the roll wants more.
    pub guests: &'static [Section],
}

/// The archetypes of a whole-camera roll.
pub(crate) const ARCHETYPES: [Archetype; 10] = [
    Archetype {
        name: "the solder bridge",
        weight: 1.2,
        core: &[(Section::Bus, &[])],
        shuffle: false,
        guests: &[
            Section::Memory,
            Section::Processor,
            Section::Rail,
            Section::Sensor,
        ],
    },
    Archetype {
        name: "the dying battery",
        weight: 1.0,
        core: &[(Section::Rail, &[Part::Sag, Part::Ripple, Part::Spikes])],
        shuffle: false,
        guests: &[
            Section::Memory,
            Section::Clock,
            Section::Processor,
            Section::Clocks,
        ],
    },
    Archetype {
        name: "the heat gun",
        weight: 1.0,
        core: &[
            (Section::Sensor, &[Part::Heat]),
            (Section::Memory, &[Part::MemoryHeat]),
        ],
        shuffle: false,
        guests: &[Section::Clock, Section::Processor, Section::Clocks],
    },
    // One of its three sections in a gentle roll, so the readout's clocks, the rarest
    // family, turn up mostly here.
    Archetype {
        name: "ribbon damage",
        weight: 1.2,
        core: &[
            (Section::Clocks, &[]),
            (Section::Reset, &[]),
            (Section::Serial, &[]),
        ],
        shuffle: true,
        guests: &[Section::Afe, Section::Processor, Section::Sensor],
    },
    Archetype {
        name: "the reclock",
        weight: 0.9,
        core: &[
            (Section::Clock, &[Part::Reclock]),
            (Section::Rail, &[Part::Ripple]),
        ],
        shuffle: false,
        guests: &[Section::Sensor, Section::Processor, Section::Memory],
    },
    Archetype {
        name: "the open body",
        weight: 0.9,
        core: &[
            (Section::Leak, &[Part::Glow]),
            (Section::Optics, &[Part::Infrared]),
            (Section::Processor, &[Part::WhiteBalance]),
        ],
        shuffle: false,
        guests: &[Section::Sensor, Section::Afe],
    },
    Archetype {
        name: "the card rot",
        weight: 0.5,
        core: &[
            (Section::Memory, &[Part::Compressed]),
            (Section::Processor, &[Part::Jpeg]),
        ],
        shuffle: false,
        guests: &[Section::Rail, Section::Bus, Section::Sensor],
    },
    Archetype {
        name: "interference",
        weight: 1.1,
        core: &[(Section::Afe, &[])],
        shuffle: false,
        guests: &[Section::Rail, Section::Clocks, Section::Processor],
    },
    Archetype {
        name: "the knock",
        weight: 0.9,
        core: &[
            (Section::Optics, &[Part::Lens]),
            (Section::Sensor, &[Part::Defects]),
        ],
        shuffle: false,
        guests: &[Section::Clocks, Section::Processor, Section::Leak],
    },
    Archetype {
        name: "the firmware",
        weight: 0.8,
        core: &[(Section::Processor, &[Part::Mosaic, Part::Jpeg])],
        shuffle: false,
        guests: &[Section::Memory, Section::Bus, Section::Sensor],
    },
];

/// Chance that a bus bend has patch resistors fitted, at severity 0 and 1.
///
/// The legacy's resistance knob, fitted more often on a gentle camera. From about 70
/// ohm they isolate the pins and the frame reads nearly clean, so they are the
/// exception: a gentle bus shows through its pins and its pot.
pub(crate) const BUS_SERIES_CHANCE: [f64; 2] = [0.25, 0.05];

/// How many of the bus's top pins the inverter and the divider never drive.
///
/// A gate's output on D10 or D11 jumps a quarter or half of the scale with every edge
/// of its sources: the frame turns to noise (the divider) or a flat field (the
/// inverter at a low pot). On D9 and below the scene reads through the bend.
pub(crate) const GATE_TOP_PINS: u8 = 2;

/// Weights of an oscillator's frequency registers: `(register, weight)`.
///
/// The frequency sets the bands' spacing more than the damage: a mains hum draws a few
/// bands across the frame, a low audio tone tens, a high one stripes within a line,
/// and a carrier near half the pixel clock a colour moire (a520-carrier-clash).
pub(crate) const FREQUENCY_REGISTERS: [(Register, f64); 4] = [
    (Register::Mains, 0.25),
    (Register::Low, 0.35),
    (Register::High, 0.3),
    (Register::Carrier, 0.1),
];

/// A band of oscillator frequencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Register {
    /// 50 or 60 Hz, a ground loop's hum.
    Mains,
    /// [`LOW_HZ`]: bands across the frame.
    Low,
    /// [`HIGH_HZ`]: stripes within a line.
    High,
    /// Near half the pixel clock, within [`CARRIER_OFFSET`] of it.
    Carrier,
}

/// The low register's span in hertz, drawn evenly on a logarithmic scale.
pub(crate) const LOW_HZ: [f64; 2] = [5.0, 2000.0];

/// The high register's span in hertz, drawn evenly on a logarithmic scale.
pub(crate) const HIGH_HZ: [f64; 2] = [2000.0, 300_000.0];

/// A carrier's largest offset from half the pixel clock, as a fraction of the pixel clock.
///
/// 0.6 % is 162 kHz at 27 MHz; a520-carrier-clash sits 121 kHz above half of it.
pub(crate) const CARRIER_OFFSET: f64 = 0.006;

/// Chance that an oscillator's bands tilt, at severity 0 and 1.
pub(crate) const SKEW_CHANCE: [f64; 2] = [0.1, 0.5];

/// Chance that the gain modulation runs from the injected oscillator, as one carrier.
pub(crate) const SHARED_CARRIER: f64 = 0.5;

/// Chance that a late CDS sample lands an even number of periods late.
///
/// An even lag subtracts the same mosaic colour, a relief; an odd one floods the frame
/// green (a520-reset-ghost's round RG1). Both are looks; the relief reads better.
pub(crate) const EVEN_LAG: f64 = 0.7;

/// Chance that a full-spectrum roll reads green as chlorophyll (`foliage_nir` above 0).
pub(crate) const FOLIAGE_CHANCE: f64 = 0.6;

/// Spread of the blue lateral colour against the red's, as a factor of its magnitude.
pub(crate) const BLUE_CA_RATIO: [f64; 2] = [0.5, 1.2];

/// Chance that a substrate roll lowers the bias for a bloom, at severity 0 and 1.
///
/// The bloom needs an exposure some three stops long, which whites out much of a
/// daylight scene, so it is the rarer branch; raised, the bias clips the highlights at
/// the camera's exposure.
pub(crate) const BLOOM_CHANCE: [f64; 2] = [0.03, 0.15];

/// How far a bloom roll lowers the bias below nominal, in volts, at severity 0 and 1.
///
/// The overflow drain takes no excess two volts below nominal (`drain_loss_v`).
pub(crate) const BLOOM_BIAS_V: [f64; 2] = [0.8, 2.5];

/// How many kinds of defect a damaged sensor shows, at severity 0 and 1.
pub(crate) const DEFECT_KINDS: [usize; 2] = [1, 3];

/// Chance that a reclock runs free, its line-start window shut, at severity 0 and 1.
///
/// Free-running, the line counter adds up the oscillator's slip: a drift of tens of
/// parts per million bands the frame with colour phase and leaves its geometry, a few
/// hundred lean and shear it, a grading the roller follows. Held by the window, the
/// picture shows nothing until the slip outruns it and then shears by much of its
/// width (a520-loose-sync), a step. Every gentle reclock runs free; from the middle of
/// the scale some hold, more as the severity grows. Above 1 at severity 0, so the
/// chance stays 1 across the gentle band.
pub(crate) const FREE_RUN_CHANCE: [f64; 2] = [1.2, 0.4];

/// A held reclock's peak slip per line against its window, at severity 0 and 1.
///
/// Interpolated on a logarithmic scale. Below 1 the window holds every line; just
/// above, the picture holds and lets go into a V that snaps back (a520-loose-sync's
/// 1.4), and from about 2 it rolls with wedges of blanking (a520-reclock-roll). The
/// step lies near 1.1 and depends on the drift's phase, and once a line lets go the
/// slip adds up until the drift brings it back, so a held reclock shears hard: the
/// broken band's 0.8 to 1.5 holds or lets go by its seed, the wrecked band's 1.9 to 3
/// rolls. A rail's ripple feeds a held oscillator its wander at the ripple's rate.
pub(crate) const LOCK_SLIP: [f64; 2] = [0.35, 3.0];

/// Height above the processor's brownout that a spike on the ripple's trough leaves the rail.
///
/// Below the brownout the frame is dead from that line on (a520-dying-battery), which
/// no band should reach.
pub(crate) const BROWNOUT_MARGIN_V: f64 = 0.03;

/// Smallest load spike a roll keeps after lowering it to stay above the brownout, in milliamperes.
///
/// Below it a spike's dip of a few tens of millivolts shows nothing; the rail keeps
/// its sag and ripple alone.
pub(crate) const SMALLEST_SPIKE_MA: f64 = 15.0;

/// Chance that a faulted SDRAM pin is a marginal contact rather than a solid one, at severity 0 and 1.
///
/// A solid row pin folds a whole band of the frame (a520-mirror-bank); a marginal
/// contact tears a few bands where its state changed between the write and the read,
/// the gentler look.
pub(crate) const MARGINAL_CHANCE: [f64; 2] = [0.85, 0.5];

/// Fraction of the time a contact under the compressed buffer is faulted, at severity 0 and 1.
///
/// A quarter of a millisecond a closure hits a burst or two of the scan (a520-card-rot,
/// 0.2 % at 8 Hz); 5 % breaks a running camera's scan into bars (a520-strip-repeat).
pub(crate) const COMPRESSED_ON_FRAC: [f64; 2] = [0.004, 0.05];

/// Mean switching rate of a contact under the compressed buffer, in hertz.
pub(crate) const COMPRESSED_SWITCH_HZ: [f64; 2] = [4.0, 12.0];

/// The light's colours a leak can take, linear sRGB relative to white, with weights.
pub(crate) const LEAK_TINTS: [([f64; 3], f64); 4] = [
    ([1.0, 1.0, 1.0], 0.5),
    // Red plastic passes red and cuts green and blue (a520-open-body).
    ([1.0, 0.4, 0.25], 0.2),
    ([1.0, 0.7, 0.35], 0.15),
    ([0.55, 0.75, 1.0], 0.15),
];

/// Chance that a leak carries no near infrared, a white glow instead of daylight's pink.
pub(crate) const LEAK_DARK_NIR: f64 = 0.25;

/// Chance that rolled hands jog at all, at severity 0 and 1.
///
/// A jog flips a switch or moves a probe, which turns a bend into another at once, so
/// most rolled hands only wander; a wrecked camera's bender jogs about half the time.
pub(crate) const DRIFT_JOG_CHANCE: [f64; 2] = [0.1, 0.5];

/// Fraction of the jog rate's clean-to-destroyed curve a roll reaches at severity 1.
///
/// Half way along the range's 0.02 to 1 Hz on its logarithmic scale is about 0.14 Hz,
/// a jog every seven seconds: often enough to see in a short clip, rare enough that a
/// bend holds between jogs.
pub(crate) const DRIFT_JOG_REACH: f64 = 0.5;

/// Significant digits of a rolled `[drift]` value.
pub(crate) const DRIFT_DIGITS: usize = 2;
