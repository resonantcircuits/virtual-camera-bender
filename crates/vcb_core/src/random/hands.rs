//! The bender's hands for a video: a rolled `[drift]` section.

use crate::preset::Drift;
use crate::random::draw::{self, Draw};
use crate::random::range::Number;
use crate::random::{Band, table, tuning};

/// Name of the stream the hands are drawn from.
const STREAM: &str = "random.drift";

/// Rolls a `[drift]` section from `seed` within `band`; see [`super::roll_drift`].
pub(crate) fn roll(seed: u64, band: Band) -> Drift {
    let ranges = table::drift();
    let severity = draw::severity(seed, band);
    let mut draw = Draw::new(draw::stream_seed(seed, STREAM), severity, band);
    let wander_frac = rounded(draw.number(&ranges.wander_frac), &ranges.wander_frac);
    let speed_hz = rounded(draw.number(&ranges.speed_hz), &ranges.speed_hz);
    let jog_hz = if draw.chance_at(tuning::DRIFT_JOG_CHANCE) {
        let t = draw.position() * tuning::DRIFT_JOG_REACH;
        rounded(ranges.jog_hz.at(t), &ranges.jog_hz)
    } else {
        0.0
    };
    Drift {
        wander_frac,
        speed_hz,
        jog_hz,
    }
}

/// `value` rounded to [`tuning::DRIFT_DIGITS`] significant digits, within `number`'s bounds.
fn rounded(value: f64, number: &Number) -> f64 {
    draw::round(value, tuning::DRIFT_DIGITS).clamp(number.min, number.max)
}
