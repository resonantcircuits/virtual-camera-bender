//! The range of one preset field: its knob's bounds and scale, and its clean and destroyed ends.

use std::fmt::{self, Display, Formatter};

use crate::math;
use crate::random::Section;

/// How a knob spreads a numeric range over its travel.
///
/// The roller interpolates between a range's clean and destroyed ends in the same
/// scale, so a logarithmic knob's values follow the severity geometrically.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// Even steps of the value.
    Linear,
    /// Even steps of the value's logarithm.
    ///
    /// A range that starts at zero reaches down to `smallest`, then zero, as the app's
    /// logarithmic sliders do.
    Log {
        /// The smallest positive value the knob shows before zero.
        smallest: f64,
    },
    /// Even steps of the logarithm of one minus the value: an efficiency shown as its loss.
    ///
    /// A charge transfer efficiency of `0.9999` is a loss of 100 parts per million;
    /// `smallest` is the smallest loss the knob shows.
    LogLoss {
        /// The smallest loss, `1 - value`, the knob shows.
        smallest: f64,
    },
}

/// A numeric field: physical bounds, the knob's scale, the clean and destroyed ends.
///
/// `min` and `max` are the knob's travel in the field's own unit, as the preset file
/// writes it. `clean` is where the field's look starts to show and `destroyed` where it
/// buries the scene; they lie within the bounds, in either order. `default` is the
/// value the preset holds when the field is not written: the section's default, or
/// the camera's value for a field that replaces one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    /// Lowest value of the knob.
    pub min: f64,
    /// Highest value of the knob.
    pub max: f64,
    /// How the knob spreads the range over its travel.
    pub scale: Scale,
    /// The value at severity 0, where the field's look starts to show.
    pub clean: f64,
    /// The value at severity 1, where the field's look buries the scene.
    pub destroyed: f64,
    /// The value when the preset does not write the field.
    pub default: f64,
}

impl Number {
    /// Returns the value at position `t` from the clean end (0) to the destroyed end (1).
    ///
    /// The interpolation runs in the range's scale and the result is clamped to the
    /// bounds; `t` outside `[0, 1]` extrapolates before the clamp.
    ///
    /// # Examples
    ///
    /// ```
    /// use vcb_core::random::{Number, Scale};
    ///
    /// let rate = Number {
    ///     min: 0.0,
    ///     max: 1000.0,
    ///     scale: Scale::Log { smallest: 0.01 },
    ///     clean: 1.0,
    ///     destroyed: 100.0,
    ///     default: 0.0,
    /// };
    /// assert!((rate.at(0.5) - 10.0).abs() < 1e-9);
    /// ```
    #[must_use]
    pub fn at(&self, t: f64) -> f64 {
        let value = match self.scale {
            Scale::Linear => self.clean + (self.destroyed - self.clean) * t,
            Scale::Log { smallest } => {
                let low = math::ln(self.clean.max(smallest));
                let high = math::ln(self.destroyed.max(smallest));
                math::exp(low + (high - low) * t)
            }
            Scale::LogLoss { smallest } => {
                let low = math::ln((1.0 - self.clean).max(smallest));
                let high = math::ln((1.0 - self.destroyed).max(smallest));
                1.0 - math::exp(low + (high - low) * t)
            }
        };
        value.clamp(self.min, self.max)
    }

    /// Returns whether `value` lies within the knob's bounds.
    #[must_use]
    pub fn contains(&self, value: f64) -> bool {
        (self.min..=self.max).contains(&value)
    }
}

/// One setting of a discrete field, as the preset file writes it, with its weights.
///
/// The roller draws a setting with a weight interpolated from `clean` to `destroyed`
/// by the severity, so a choice can grow more likely as the roll grows worse.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The setting as the file writes it, such as `"invert"`, `"pin:10"` or `"3"`.
    pub label: String,
    /// Weight of the setting at severity 0.
    pub clean: f64,
    /// Weight of the setting at severity 1.
    pub destroyed: f64,
}

impl Choice {
    /// Returns the setting's weight at severity `severity`.
    #[must_use]
    pub fn weight(&self, severity: f64) -> f64 {
        (self.clean + (self.destroyed - self.clean) * severity).max(0.0)
    }
}

/// A discrete field: its settings with their weights, and how many a roll picks.
///
/// Most fields take one setting; a list of pins takes several, as many as
/// `clean_count` at severity 0 growing to `destroyed_count` at severity 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Choices {
    /// The settings in the order a panel lists them.
    pub items: Vec<Choice>,
    /// Index of the setting the preset holds when it does not write the field, if any.
    pub default: Option<usize>,
    /// Settings a roll picks at severity 0.
    pub clean_count: usize,
    /// Settings a roll picks at severity 1.
    pub destroyed_count: usize,
}

impl Choices {
    /// Returns the index of the setting labelled `label`, if any.
    #[must_use]
    pub fn position(&self, label: &str) -> Option<usize> {
        self.items.iter().position(|item| item.label == label)
    }
}

/// A switch: off or on, with the chance that a roll turns it on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Switch {
    /// The position when the preset does not write the field.
    pub default: bool,
    /// Chance that a roll turns the switch on at severity 0.
    pub clean: f64,
    /// Chance that a roll turns the switch on at severity 1.
    pub destroyed: f64,
}

impl Switch {
    /// Returns the chance that a roll turns the switch on at severity `severity`.
    #[must_use]
    pub fn chance(&self, severity: f64) -> f64 {
        (self.clean + (self.destroyed - self.clean) * severity).clamp(0.0, 1.0)
    }
}

/// What kind of value a field holds, with the range of each kind.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A number on a knob.
    Number(Number),
    /// One or several of a list of settings.
    Choices(Choices),
    /// A switch.
    Switch(Switch),
}

/// How the bender's hands move a field while a video records, under the preset's `[drift]`.
///
/// A knob wanders around the preset's value on a smooth track; a switch, a selector or
/// a probe jumps to another setting when a jog lands on it; everything else holds still
/// for the whole take. See [`drift`](crate::drift).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Motion {
    /// A knob the hands turn: the value wanders around the preset's.
    Wander,
    /// A switch, a selector or a probe the hands move now and then: a jog picks another setting.
    Jog,
    /// A field no hand moves during a take, such as a property of the unit or a menu setting.
    Fixed {
        /// Why the field holds still, in a phrase.
        reason: &'static str,
    },
}

impl Motion {
    /// Returns whether the field holds still during a take.
    #[must_use]
    pub fn is_fixed(self) -> bool {
        matches!(self, Self::Fixed { .. })
    }
}

/// The range of one preset field, addressed by its key in the preset file.
///
/// The key is the field's path in the file, `bend.rail.load_ma` for `[bend.rail]
/// load_ma`. A field of a block or a list of tables continues the path
/// (`bend.afe.inject.freq_hz`, `bend.memory.faults.pin`), and the elements of an
/// array field share its one range (`bend.optics.decentre_frac` for both axes).
///
/// # Examples
///
/// ```
/// use vcb_core::Camera;
/// use vcb_core::random::{Kind, Ranges, Section};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// let camera: Camera = toml::from_str(&std::fs::read_to_string(format!("{root}/cameras/a520.toml"))?)?;
/// let ranges = Ranges::new(&camera);
/// let load = ranges.get("bend.rail.load_ma").expect("the rail's load has a range");
/// assert_eq!(load.section(), Section::Rail);
/// assert_eq!(load.unit(), "mA");
/// let Kind::Number(number) = load.kind() else { panic!("a number") };
/// assert!(number.contains(number.destroyed));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Range {
    key: &'static str,
    section: Section,
    unit: &'static str,
    kind: Kind,
    motion: Motion,
}

impl Range {
    /// Creates the range of the field `key` in `section`.
    ///
    /// A number wanders under drift and a setting or a switch jogs, until
    /// [`hold`](Self::hold) fixes the field.
    pub(crate) fn new(key: &'static str, section: Section, unit: &'static str, kind: Kind) -> Self {
        let motion = match kind {
            Kind::Number(_) => Motion::Wander,
            Kind::Choices(_) | Kind::Switch(_) => Motion::Jog,
        };
        Self {
            key,
            section,
            unit,
            kind,
            motion,
        }
    }

    /// Fixes the field during a take, for `reason`.
    pub(crate) fn hold(&mut self, reason: &'static str) {
        self.motion = Motion::Fixed { reason };
    }

    /// The field's path in the preset file, such as `bend.rail.load_ma`.
    #[must_use]
    pub fn key(&self) -> &'static str {
        self.key
    }

    /// The roller's section the field belongs to.
    #[must_use]
    pub fn section(&self) -> Section {
        self.section
    }

    /// The unit of the field's value as the file writes it; empty for a ratio or a setting.
    #[must_use]
    pub fn unit(&self) -> &'static str {
        self.unit
    }

    /// The kind of value and its range.
    #[must_use]
    pub fn kind(&self) -> &Kind {
        &self.kind
    }

    /// The numeric range, if the field holds a number.
    #[must_use]
    pub fn number(&self) -> Option<&Number> {
        match &self.kind {
            Kind::Number(number) => Some(number),
            _ => None,
        }
    }

    /// The settings, if the field holds one or several of a list.
    #[must_use]
    pub fn choices(&self) -> Option<&Choices> {
        match &self.kind {
            Kind::Choices(choices) => Some(choices),
            _ => None,
        }
    }

    /// The switch, if the field is one.
    #[must_use]
    pub fn switch(&self) -> Option<&Switch> {
        match &self.kind {
            Kind::Switch(switch) => Some(switch),
            _ => None,
        }
    }

    /// How the bender's hands move the field during a video under `[drift]`.
    ///
    /// Numbers wander and settings jog, except the fields that are no knob: a property
    /// of the unit (its defects, the glass's colour error, a soldered component), how
    /// the scene's near infrared is estimated, a setting of the processor's firmware,
    /// or where a fault sits; [`Motion::Fixed`] gives the reason.
    #[must_use]
    pub fn motion(&self) -> Motion {
        self.motion
    }
}

impl Display for Range {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let unit = if self.unit.is_empty() {
            String::new()
        } else {
            format!(" {}", self.unit)
        };
        match &self.kind {
            Kind::Number(number) => write!(
                f,
                "{}: {} to {}{unit}, clean {} to destroyed {}",
                self.key, number.min, number.max, number.clean, number.destroyed
            ),
            Kind::Choices(choices) => {
                let labels: Vec<&str> = choices.items.iter().map(|c| c.label.as_str()).collect();
                write!(f, "{}: {}", self.key, labels.join(", "))
            }
            Kind::Switch(_) => write!(f, "{}: off or on", self.key),
        }
    }
}
