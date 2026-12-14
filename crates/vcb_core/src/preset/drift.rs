//! The `[drift]` section: the bender's hands on the knobs during a video.

use crate::Error;
use crate::validate::within;

/// Default fraction of each knob's working span the hands wander either way.
///
/// PROVISIONAL, by eye: a tenth of the way from where a knob's look starts to where it
/// buries the scene moves a bend visibly without turning it into another.
const DEFAULT_WANDER_FRAC: f64 = 0.1;

/// Default rate at which the hands take a new heading, in hertz.
///
/// PROVISIONAL: a hand that settles on a knob for a second or two at a time.
const DEFAULT_SPEED_HZ: f64 = 0.5;

/// The `[drift]` section: the bender's hands on the knobs while a video records.
///
/// A still is one exposure with the knobs where the preset puts them. During a video
/// the bender's hands stay on the circuit: every knob the preset sets wanders around
/// its value on a smooth track of its own, and now and then a jog flips one switch or
/// moves one probe. `wander_frac` is how far a knob wanders either way, as a fraction
/// of its working span (from where its look starts to where it buries the scene, on
/// the knob's own scale; see [`random::Ranges`](crate::random::Ranges)); `speed_hz`
/// how often the hands take a new heading; `jog_hz` the mean rate of jogs. A knob at
/// zero (a part not fitted), a field the preset leaves to the camera and a section the
/// preset does not set never move: drift moves hands, it never patches in a bend. See
/// [`drift`](crate::drift) for the tracks and the jogs.
///
/// `wander_frac = 0` with `jog_hz = 0` leaves the video as it is without the section.
///
/// ```toml
/// [drift]
/// wander_frac = 0.1      # each knob wanders a tenth of its working span either way
/// speed_hz = 0.5         # a new heading every two seconds
/// jog_hz = 0.05          # a switch flipped or a probe moved every 20 s on average
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct Drift {
    /// How far each knob wanders either way, as a fraction of its working span, in `[0, 1]`.
    ///
    /// The span runs from the knob's clean end to its destroyed end on its own scale
    /// (a logarithmic knob wanders in its logarithm). The value stays within the
    /// knob's bounds.
    pub wander_frac: f64,
    /// How often the hands take a new heading, in hertz, above 0 and at most 10.
    ///
    /// The track passes a new random point every `1 / speed_hz` seconds and moves
    /// smoothly between them, so most of its motion lies below `speed_hz`.
    pub speed_hz: f64,
    /// Mean rate of jogs, in hertz, from 0 to 10; 0 has none.
    ///
    /// Jogs arrive as a Poisson process in the video's time. Each flips one switch
    /// (a source pin's DIP switch, the gate function, the target, the pot's node, the
    /// common bus, an oscillator's waveform) or moves one probe of a memory fault (its
    /// pin, its rail, a bridge's other pin) to another setting.
    pub jog_hz: f64,
}

impl Default for Drift {
    /// Returns hands that wander a tenth of each knob's span at half a hertz, with no jogs.
    fn default() -> Self {
        Self {
            wander_frac: DEFAULT_WANDER_FRAC,
            speed_hz: DEFAULT_SPEED_HZ,
            jog_hz: 0.0,
        }
    }
}

impl Drift {
    /// Fastest accepted `speed_hz` and `jog_hz`, in hertz.
    ///
    /// A hand's tremor runs at about 10 Hz (physiological tremor, 8 to 12 Hz); a faster
    /// track is a value changing from frame to frame, which no hand does.
    pub const MAX_RATE_HZ: f64 = 10.0;

    /// Returns whether the hands move nothing: no wander and no jogs.
    ///
    /// An inert section renders a video byte-identically to none.
    #[must_use]
    pub fn is_inert(&self) -> bool {
        self.wander_frac == 0.0 && self.jog_hz == 0.0
    }

    /// Checks every value of the section.
    pub(crate) fn validate(&self) -> Result<(), Error> {
        within("drift.wander_frac", self.wander_frac, 0.0, 1.0)?;
        if !(self.speed_hz.is_finite() && self.speed_hz > 0.0 && self.speed_hz <= Self::MAX_RATE_HZ)
        {
            return Err(Error::config(format!(
                "drift.speed_hz must lie in (0, {}], got {}",
                Self::MAX_RATE_HZ,
                self.speed_hz
            )));
        }
        within("drift.jog_hz", self.jog_hz, 0.0, Self::MAX_RATE_HZ)
    }
}
