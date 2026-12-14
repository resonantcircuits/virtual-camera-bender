//! Draws for one part of a roll: a PCG stream and the roll's latent severity.

use crate::noise::{self, Pcg32};
use crate::random::range::{Choices, Number, Switch};
use crate::random::{Band, tuning};

/// Scale that maps a 53-bit integer onto `[0, 1)`, exact in an `f64` mantissa.
const UNIT_53: f64 = 1.0 / 9_007_199_254_740_992.0;

/// Salt of the stream that draws a roll's latent severity.
const SEVERITY_SALT: u32 = noise::salt("random.severity");

/// Salt mixed into every section's stream.
const SECTION_SALT: u32 = noise::salt("random.section");

/// Returns the seed of the stream named `name` within the roll of `seed`.
pub(crate) fn stream_seed(seed: u64, name: &str) -> u64 {
    noise::stage_seed(seed, noise::salt(name) ^ SECTION_SALT)
}

/// Returns the latent severity of the roll of `seed` within `band`.
///
/// The same seed and band give the same severity whatever the roll covers, so a
/// section re-rolled with a whole camera's seed and band takes the camera's severity.
pub(crate) fn severity(seed: u64, band: Band) -> f64 {
    let [low, high] = tuning::band(band).span;
    let mut rng = Pcg32::new(noise::stage_seed(seed, SEVERITY_SALT), 0);
    low + (high - low) * unit(&mut rng)
}

/// Returns a uniform value in `[0, 1)` from two draws of `rng`.
fn unit(rng: &mut Pcg32) -> f64 {
    let high = u64::from(rng.next_u32()) << 21;
    let low = u64::from(rng.next_u32() >> 11);
    (high | low) as f64 * UNIT_53
}

/// Linear interpolation from `pair[0]` at 0 to `pair[1]` at 1.
pub(crate) fn lerp(pair: [f64; 2], t: f64) -> f64 {
    pair[0] + (pair[1] - pair[0]) * t
}

/// The draws of one part of a roll, all following its latent severity.
#[derive(Debug, Clone)]
pub(crate) struct Draw {
    rng: Pcg32,
    severity: f64,
    reach: [f64; 2],
}

impl Draw {
    /// Creates the draws of the stream seeded with `seed` at `severity` within `band`.
    pub(crate) fn new(seed: u64, severity: f64, band: Band) -> Self {
        Self {
            rng: Pcg32::new(seed, 0),
            severity,
            reach: tuning::band(band).reach,
        }
    }

    /// The roll's latent severity.
    pub(crate) fn severity(&self) -> f64 {
        self.severity
    }

    /// A uniform value in `[0, 1)`.
    pub(crate) fn unit(&mut self) -> f64 {
        unit(&mut self.rng)
    }

    /// A uniform value in `[pair[0], pair[1])`.
    pub(crate) fn uniform(&mut self, pair: [f64; 2]) -> f64 {
        lerp(pair, self.unit())
    }

    /// A value evenly spread on a logarithmic scale over `[pair[0], pair[1])`, both positive.
    pub(crate) fn log_uniform(&mut self, pair: [f64; 2]) -> f64 {
        let t = self.unit();
        let low = crate::math::ln(pair[0]);
        let high = crate::math::ln(pair[1]);
        crate::math::exp(low + (high - low) * t)
    }

    /// Whether an event of probability `p` happens.
    pub(crate) fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }

    /// Whether an event happens whose probability moves from `pair[0]` to `pair[1]` with severity.
    pub(crate) fn chance_at(&mut self, pair: [f64; 2]) -> bool {
        let p = lerp(pair, self.severity);
        self.chance(p)
    }

    /// `1` or `-1`, evenly.
    pub(crate) fn sign(&mut self) -> f64 {
        if self.chance(0.5) { 1.0 } else { -1.0 }
    }

    /// The severity jittered by [`tuning::JITTER`] and kept within the band's reach.
    pub(crate) fn position(&mut self) -> f64 {
        let jitter = (self.unit() * 2.0 - 1.0) * tuning::JITTER;
        (self.severity + jitter).clamp(self.reach[0], self.reach[1])
    }

    /// The value of `number` at a jittered position along its clean-to-destroyed curve.
    pub(crate) fn number(&mut self, number: &Number) -> f64 {
        let t = self.position();
        number.at(t)
    }

    /// The value of `number` at a uniform position between its clean and destroyed ends.
    ///
    /// For values that set the look's kind rather than its strength, such as a band's
    /// spacing or a glow's spread.
    pub(crate) fn free(&mut self, number: &Number) -> f64 {
        let t = self.unit();
        number.at(t)
    }

    /// Whether `switch` turns on at the roll's severity.
    pub(crate) fn switch(&mut self, switch: &Switch) -> bool {
        let p = switch.chance(self.severity);
        self.chance(p)
    }

    /// A count from `pair[0]` at severity 0 to `pair[1]` at 1, jittered, rounded at random.
    ///
    /// The legacy's `countForSeverity`: the fractional part rounds up with its own
    /// probability, so the mean count follows the severity smoothly.
    pub(crate) fn count(&mut self, pair: [usize; 2]) -> usize {
        let [low, high] = pair;
        if high <= low {
            return low;
        }
        let jitter = (self.unit() * 2.0 - 1.0) * tuning::COUNT_JITTER;
        let t = (self.severity + jitter).clamp(0.0, 1.0);
        let exact = low as f64 + (high - low) as f64 * t;
        let whole = exact.floor();
        let up = usize::from(self.chance(exact - whole));
        (whole as usize + up).min(high)
    }

    /// The index of one setting of `choices`, weighted at the roll's severity.
    ///
    /// Returns `None` if no setting has weight.
    pub(crate) fn pick(&mut self, choices: &Choices) -> Option<usize> {
        let weights: Vec<f64> = choices
            .items
            .iter()
            .map(|item| item.weight(self.severity))
            .collect();
        self.weighted_index(&weights)
    }

    /// Indices of several distinct settings of `choices`, as many as its count at the severity.
    pub(crate) fn pick_many(&mut self, choices: &Choices) -> Vec<usize> {
        let count = self.count([choices.clean_count, choices.destroyed_count]);
        let mut weights: Vec<f64> = choices
            .items
            .iter()
            .map(|item| item.weight(self.severity))
            .collect();
        let mut picked = Vec::with_capacity(count);
        while picked.len() < count {
            let Some(index) = self.weighted_index(&weights) else {
                break;
            };
            weights[index] = 0.0;
            picked.push(index);
        }
        picked
    }

    /// One of `items`, with the weights beside them.
    ///
    /// # Panics
    ///
    /// Panics if no item has weight: the tables are built with weight.
    pub(crate) fn weighted<T: Copy>(&mut self, items: &[(T, f64)]) -> T {
        let weights: Vec<f64> = items.iter().map(|&(_, weight)| weight).collect();
        let index = self
            .weighted_index(&weights)
            .unwrap_or_else(|| panic!("no weighted item among {} has weight", items.len()));
        items[index].0
    }

    /// An index drawn in proportion to `weights`; `None` if they sum to zero.
    pub(crate) fn weighted_index(&mut self, weights: &[f64]) -> Option<usize> {
        let total: f64 = weights.iter().sum();
        if total <= 0.0 {
            return None;
        }
        let mut target = self.unit() * total;
        let last = weights.iter().rposition(|&weight| weight > 0.0)?;
        for (index, &weight) in weights.iter().enumerate() {
            if weight <= 0.0 {
                continue;
            }
            if target < weight || index == last {
                return Some(index);
            }
            target -= weight;
        }
        Some(last)
    }

    /// Shuffles `items` in place (Fisher-Yates).
    pub(crate) fn shuffle<T>(&mut self, items: &mut [T]) {
        for index in (1..items.len()).rev() {
            let other = (self.unit() * (index + 1) as f64) as usize;
            items.swap(index, other.min(index));
        }
    }
}

/// Rounds `value` to `digits` significant digits, as the preset file will show it.
///
/// Formatting and parsing are exactly rounded, so the result is the same everywhere.
pub(crate) fn round(value: f64, digits: usize) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    let precision = digits.saturating_sub(1);
    format!("{value:.precision$e}").parse().unwrap_or(value)
}

/// Rounds `value` to `decimals` places after the point.
pub(crate) fn round_places(value: f64, decimals: usize) -> f64 {
    format!("{value:.decimals$}").parse().unwrap_or(value)
}
