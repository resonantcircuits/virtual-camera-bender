//! The bender's hands on the knobs during a video: the preset's `[drift]`, frame by frame.
//!
//! A still is one exposure with the knobs where the preset puts them. During a video the
//! bender keeps a hand on the circuit, and [`Hands`] gives the preset as the hands hold
//! it at any time into the take: [`Hands::at`] returns an ordinary [`Preset`] that the
//! simulator applies before the frame through its kept reconfiguration
//! ([`Simulator::drift_to`](crate::Simulator::drift_to)), so the analog state carries on
//! as when a knob turns on the running camera.
//!
//! # What moves
//!
//! The range table ([`random::Ranges`](crate::random::Ranges)) says how each field
//! moves ([`Motion`]). A knob ([`Motion::Wander`]) wanders around the preset's value; a
//! switch, a selector or a probe ([`Motion::Jog`]) jumps to another setting when a jog
//! lands on it; the rest ([`Motion::Fixed`]) holds still: the unit's defects, soldered
//! components, the glass, the scene's near-infrared estimate, where the body is open
//! and the processor's firmware settings. Only what the preset sets moves: a section
//! the preset does not set, a field it leaves to the camera (`None`) and a knob at zero
//! (a load, a rate or an offset of nothing: a part not fitted) stay as they are, as does
//! a knob of a logarithmic scale below its smallest step. Drift moves hands; it never
//! patches in a bend.
//!
//! # The tracks
//!
//! Each knob has a track of its own: a Catmull-Rom spline through random points, one
//! every `1 / speed_hz` seconds, each drawn from a hash of the preset's seed, the
//! field's key, its place in a list and the point's number, and scaled so the track
//! stays within ±1. It is smooth (its first derivative is continuous), zero-mean and
//! band-limited (most of its motion lies below `speed_hz`), and independent between
//! fields. The knob's value moves `wander_frac` times the track times the knob's working
//! span, from its clean end to its destroyed end, on the knob's own scale: a
//! logarithmic knob wanders in its logarithm, the transfer efficiency in the logarithm
//! of its loss. The value stays within the knob's bounds, widened to the preset's value
//! if that lies outside them.
//!
//! Over the first `1 / speed_hz` seconds a smooth ramp takes the hands from the
//! preset's values onto their tracks, so the take starts where the preset is: at time 0
//! every value is the preset's, bit for bit, and frame 0 of a video renders the bytes of
//! the still. A step across a bend's threshold, where the look changes at once rather
//! than by degrees (the reclock's shear once the slip outruns the line-start window, the
//! rail's lockout), shows as a jump in the video, as it would under a real hand.
//!
//! # The jogs
//!
//! Jogs arrive as a Poisson process of rate `jog_hz` in the video's time, the first after
//! time 0. Each picks one control the preset sets, evenly among those that can move, and
//! sets it to another setting, weighted as the roller weighs the settings at the middle
//! of its scale: one source pin's DIP switch flipped (never the last one off), another
//! target, gate function or pot node, the common bus jumper flipped, an oscillator's
//! waveform switched, a memory fault's probe moved to a pin no fault of its list holds,
//! moved between the rails (`low` and `high`), or a bridge's other end moved. Every jog
//! changes exactly one setting, and the preset stays valid against the camera, whose
//! pins the range table lists. A jog that rewires the bus bend returns it to power-on,
//! as rewiring on the running camera does ([`Reconfigured`](crate::Reconfigured)).
//!
//! # Time and determinism
//!
//! The values depend on the time alone, `index / fps` for a frame of a video: the same
//! seed, preset and time give the same preset on every platform, at any frame rate, and
//! a scrub or a restart at a frame gives the values that playing through to it gives.
//! The randomness is the crate's own ([`noise`]) and the maths [`math`]'s.
//!
//! # Examples
//!
//! ```
//! use vcb_core::drift::Hands;
//! use vcb_core::preset::{Drift, RailBend};
//! use vcb_core::{Camera, Preset};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
//! let camera: Camera = toml::from_str(&std::fs::read_to_string(format!("{root}/cameras/a520.toml"))?)?;
//! let mut preset = Preset::new("a520");
//! preset.bend.rail = Some(RailBend { load_ma: 100.0, ..RailBend::default() });
//! preset.drift = Some(Drift::default());
//!
//! let mut hands = Hands::new(&camera, &preset);
//! assert_eq!(hands.at(0.0), preset, "the take starts at the preset");
//! let later = hands.at(4.0);
//! let load = later.bend.rail.map(|rail| rail.load_ma);
//! assert_ne!(load, Some(100.0), "the load wanders");
//! assert_eq!(hands.at(4.0), later, "the same time gives the same values");
//! # Ok(())
//! # }
//! ```

use crate::afe::{GainMod, Inject, Wave};
use crate::bus::{Function, PotNode, Target};
use crate::math;
use crate::noise::{self, Pcg32};
use crate::preset::{
    AddressFault, AfeBend, Bend, BusBend, ClockBend, DataFault, Drift, FaultKind, IspOverride,
    LeakBend, MemoryBend, OpticsBend, RailBend, ReclockBend, ResetBend, SensorBend, SensorOverride,
    SerialBend,
};
use crate::random::{Choices, Motion, Number, Ranges, Scale};
use crate::{Camera, Preset};

/// Salt of the tracks' points.
const TRACK_SALT: u32 = noise::salt("drift.track");

/// Salt of the jogs' arrival times.
const ARRIVAL_SALT: u32 = noise::salt("drift.jog.arrival");

/// Salt of the jogs' choices; each jog draws from the stream of its number.
const PICK_SALT: u32 = noise::salt("drift.jog.pick");

/// Largest magnitude of a track's points.
///
/// A Catmull-Rom spline's four basis functions sum in magnitude to at most 1.25 (at
/// the middle of a segment), so points within ±0.8 keep the track within ±1.
const POINT_SCALE: f64 = 0.8;

/// Severity at which a jog weighs the range table's settings: the middle of the scale.
///
/// A jog is a hand's move, not a roll, so it favours neither the clean nor the
/// destroyed end's settings.
const JOG_SEVERITY: f64 = 0.5;

/// Scale that maps a 53-bit integer onto `[0, 1)`, exact in an `f64` mantissa.
const UNIT_53: f64 = 1.0 / 9_007_199_254_740_992.0;

/// The preset as the bender's hands hold it at any time of a video.
///
/// Built once for a camera and a preset; [`at`](Self::at) gives the drifted preset at
/// a time. It keeps the jogs it has replayed, so a video played forward replays each
/// jog once; an earlier time replays them from the start, with the same result.
///
/// # Examples
///
/// ```
/// use vcb_core::drift::Hands;
/// use vcb_core::{Camera, Preset};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// let camera: Camera = toml::from_str(&std::fs::read_to_string(format!("{root}/cameras/a520.toml"))?)?;
/// let preset = Preset::new("a520");
/// let mut hands = Hands::new(&camera, &preset);
/// assert!(hands.is_inert(), "no [drift]: the hands hold still");
/// assert_eq!(hands.at(10.0), preset);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct Hands {
    ranges: Ranges,
    base: Preset,
    drift: Drift,
    seed: u64,
    jogs: Jogs,
}

impl Hands {
    /// Builds the hands of `preset` on `camera`, whose range table bounds every move.
    #[must_use]
    pub fn new(camera: &Camera, preset: &Preset) -> Self {
        let drift = preset.drift.unwrap_or(Drift {
            wander_frac: 0.0,
            jog_hz: 0.0,
            ..Drift::default()
        });
        Self {
            ranges: Ranges::new(camera),
            base: preset.clone(),
            drift,
            seed: preset.seed,
            jogs: Jogs::start(preset, drift.jog_hz),
        }
    }

    /// Builds the hands of `preset` on `camera` if they move anything; `None` if inert.
    pub(crate) fn active(camera: &Camera, preset: &Preset) -> Option<Self> {
        preset
            .drift
            .filter(|drift| !drift.is_inert())
            .map(|_| Self::new(camera, preset))
    }

    /// Returns whether the hands move nothing: no `[drift]`, or one without wander or jogs.
    #[must_use]
    pub fn is_inert(&self) -> bool {
        self.drift.is_inert()
    }

    /// Returns the preset the hands hold, as set.
    #[must_use]
    pub fn preset(&self) -> &Preset {
        &self.base
    }

    /// Returns the preset as the hands hold it `time_s` seconds into the take.
    ///
    /// At time 0, and at any time for inert hands, it is the preset itself; times before
    /// 0 are taken as 0. The result validates and resolves against the camera whenever
    /// the preset does.
    ///
    /// # Panics
    ///
    /// Panics if `time_s` is not finite: a frame's time is a finite number of seconds.
    pub fn at(&mut self, time_s: f64) -> Preset {
        assert!(
            time_s.is_finite(),
            "a time into the take must be finite, got {time_s}"
        );
        let time_s = time_s.max(0.0);
        let mut preset = self.jogged(time_s).clone();
        let Drift {
            wander_frac,
            speed_hz,
            ..
        } = self.drift;
        if wander_frac > 0.0 {
            let x = time_s * speed_hz;
            let reach = wander_frac * ramp(x);
            let (ranges, seed) = (&self.ranges, self.seed);
            numbers(&mut preset, &mut |key, index, value| {
                let range = ranges
                    .get(key)
                    .unwrap_or_else(|| panic!("the range table has no range {key:?}"));
                if range.motion() != Motion::Wander {
                    return;
                }
                let number = range
                    .number()
                    .unwrap_or_else(|| panic!("the range {key:?} is not a number"));
                let offset = reach * track(seed, key, index, x);
                *value = wander(number, *value, offset);
            });
        }
        preset
    }

    /// Returns the preset with every jog up to `time_s` applied.
    fn jogged(&mut self, time_s: f64) -> &Preset {
        if time_s < self.jogs.time_s {
            self.jogs = Jogs::start(&self.base, self.drift.jog_hz);
        }
        while self.jogs.next_s <= time_s {
            let mut rng = Pcg32::new(noise::stage_seed(self.seed, PICK_SALT), self.jogs.count);
            jog(&mut self.jogs.preset, &self.ranges, &mut rng);
            self.jogs.count += 1;
            self.jogs.next_s += interval(&mut self.jogs.arrivals, self.drift.jog_hz);
        }
        self.jogs.time_s = time_s;
        &self.jogs.preset
    }
}

/// Returns the preset as the hands hold it `time_s` seconds into a video.
///
/// A shorthand for [`Hands::new`] and [`Hands::at`], which replays every jog up to
/// `time_s`; build a [`Hands`] to step through a video.
///
/// # Panics
///
/// Panics if `time_s` is not finite.
#[must_use]
pub fn drifted(camera: &Camera, preset: &Preset, time_s: f64) -> Preset {
    Hands::new(camera, preset).at(time_s)
}

/// The jogs replayed so far: the preset with them applied and where the next one lands.
#[derive(Debug, Clone)]
struct Jogs {
    /// The latest time the jogs were replayed to.
    time_s: f64,
    /// The preset with the jogs before `next_s` applied.
    preset: Preset,
    /// How many jogs are applied.
    count: u64,
    /// When the next jog lands; infinite without jogs.
    next_s: f64,
    /// The stream of the intervals between jogs.
    arrivals: Pcg32,
}

impl Jogs {
    /// The jogs of `preset` at rate `jog_hz`, none applied.
    fn start(preset: &Preset, jog_hz: f64) -> Self {
        let mut arrivals = Pcg32::new(noise::stage_seed(preset.seed, ARRIVAL_SALT), 0);
        let next_s = if jog_hz > 0.0 {
            interval(&mut arrivals, jog_hz)
        } else {
            f64::INFINITY
        };
        Self {
            time_s: 0.0,
            preset: preset.clone(),
            count: 0,
            next_s,
            arrivals,
        }
    }
}

/// A uniform value in `(0, 1)` from two draws of `rng`.
fn unit(rng: &mut Pcg32) -> f64 {
    let high = u64::from(rng.next_u32()) << 21;
    let low = u64::from(rng.next_u32() >> 11);
    ((high | low) as f64 + 0.5) * UNIT_53
}

/// The time to the next jog of a Poisson process at `rate_hz`: exponential, always positive.
fn interval(rng: &mut Pcg32, rate_hz: f64) -> f64 {
    -math::ln(unit(rng)) / rate_hz
}

/// The ramp from the preset onto the tracks at `x` track periods: 0 at 0, 1 from 1, smooth.
fn ramp(x: f64) -> f64 {
    if x >= 1.0 {
        1.0
    } else {
        x * x * (3.0 - 2.0 * x)
    }
}

/// The track of field `key` (element `index` of a list) at `x` track periods, within ±1.
///
/// A Catmull-Rom spline through hashed points at the whole periods, so its first
/// derivative is continuous.
fn track(seed: u64, key: &str, index: u32, periods: f64) -> f64 {
    let salt = noise::salt(key) ^ TRACK_SALT;
    let whole = periods.floor();
    let along = periods - whole;
    // Points k - 1 to k + 2 around the segment from k, numbered from k - 1 + 1 >= 0.
    let first = whole as u64;
    let point = |offset: u64| {
        let number = (first + offset) as u32;
        POINT_SCALE * f64::from(noise::signed(number, index, salt, seed))
    };
    let [before, start, end, after] = [point(0), point(1), point(2), point(3)];
    let slope = 0.5 * (end - before);
    let curve = before - 2.5 * start + 2.0 * end - 0.5 * after;
    let turn = 1.5 * (start - end) + 0.5 * (after - before);
    start + along * (slope + along * (curve + along * turn))
}

/// Returns `value` moved `offset` working spans of `number` along its scale, within its bounds.
///
/// A value at zero, or below a logarithmic knob's smallest step, stays: the part is not
/// fitted. The bounds widen to include `value`, so a preset beyond a knob's travel
/// wanders back into it but no further out.
fn wander(number: &Number, value: f64, offset: f64) -> f64 {
    if offset == 0.0 || value == 0.0 || !value.is_finite() {
        return value;
    }
    let (low, high) = (number.min.min(value), number.max.max(value));
    let moved = match number.scale {
        Scale::Linear => value + offset * (number.destroyed - number.clean).abs(),
        Scale::Log { smallest } => {
            if value < smallest {
                return value;
            }
            let span = (math::ln(number.destroyed.max(smallest))
                - math::ln(number.clean.max(smallest)))
            .abs();
            math::exp(math::ln(value) + offset * span)
        }
        Scale::LogLoss { smallest } => {
            let loss = 1.0 - value;
            if loss < smallest {
                return value;
            }
            let span = (math::ln((1.0 - number.destroyed).max(smallest))
                - math::ln((1.0 - number.clean).max(smallest)))
            .abs();
            1.0 - math::exp(math::ln(loss) + offset * span)
        }
    };
    moved.clamp(low, high)
}

/// Keys of the elements of a three-element array field.
type Keys3 = [&'static str; 3];

/// Keys of the elements of a two-element array field.
type Keys2 = [&'static str; 2];

/// Calls `turn` with the key, list index and value of every number `preset` sets.
///
/// Every field of every section is named, so a field added to a section fails to
/// compile here until its key is given; the range table decides which of them move.
#[expect(
    clippy::too_many_lines,
    reason = "one block per section, every field named"
)]
#[expect(
    clippy::unneeded_field_pattern,
    reason = "every field is named so that a new one fails to compile"
)]
fn numbers(preset: &mut Preset, turn: &mut impl FnMut(&'static str, u32, &mut f64)) {
    let Preset {
        camera: _,
        description: _,
        seed: _,
        readout: _,
        scene: _,
        sensor,
        bend,
        isp,
        drift: _,
    } = preset;
    let Bend {
        bus,
        clocks,
        afe,
        optics,
        sensor: sensor_bend,
        rail,
        clock,
        memory,
        reset,
        serial,
        leak,
    } = bend;
    if let Some(BusBend {
        source_pins: _,
        target: _,
        function: _,
        cap_uf,
        pot_kohm,
        pot_node: _,
        series_ohm,
        common_bus: _,
    }) = bus
    {
        turn("bend.bus.cap_uf", 0, cap_uf);
        turn("bend.bus.pot_kohm", 0, pot_kohm);
        turn("bend.bus.series_ohm", 0, series_ohm);
    }
    if let Some(ClockBend {
        cte,
        v_pulse_drop_hz,
        v_stall_lines,
        h_glitch_hz,
        h_shift_frac,
    }) = clocks
    {
        if let Some(cte) = cte {
            turn("bend.clocks.cte", 0, cte);
        }
        turn("bend.clocks.v_pulse_drop_hz", 0, v_pulse_drop_hz);
        turn("bend.clocks.v_stall_lines", 0, v_stall_lines);
        turn("bend.clocks.h_glitch_hz", 0, h_glitch_hz);
        turn("bend.clocks.h_shift_frac", 0, h_shift_frac);
    }
    if let Some(AfeBend {
        inject,
        gain_mod,
        cds_lag_px,
        cds_mix,
    }) = afe
    {
        if let Some(Inject {
            wave: _,
            freq_hz,
            amplitude_v,
            phase_skew,
        }) = inject
        {
            turn("bend.afe.inject.freq_hz", 0, freq_hz);
            turn("bend.afe.inject.amplitude_v", 0, amplitude_v);
            turn("bend.afe.inject.phase_skew", 0, phase_skew);
        }
        if let Some(GainMod {
            wave: _,
            freq_hz,
            depth,
            phase_skew,
        }) = gain_mod
        {
            turn("bend.afe.gain_mod.freq_hz", 0, freq_hz);
            turn("bend.afe.gain_mod.depth", 0, depth);
            turn("bend.afe.gain_mod.phase_skew", 0, phase_skew);
        }
        turn("bend.afe.cds_lag_px", 0, cds_lag_px);
        turn("bend.afe.cds_mix", 0, cds_mix);
    }
    if let Some(OpticsBend {
        ir_cut_pulled_frac,
        nir_weights,
        foliage_nir,
        nir_scale,
        lateral_ca_frac,
        decentre_frac,
    }) = optics
    {
        const NIR: Keys3 = [
            "bend.optics.nir_weights[0]",
            "bend.optics.nir_weights[1]",
            "bend.optics.nir_weights[2]",
        ];
        const CA: Keys2 = [
            "bend.optics.lateral_ca_frac[0]",
            "bend.optics.lateral_ca_frac[1]",
        ];
        const DECENTRE: Keys2 = [
            "bend.optics.decentre_frac[0]",
            "bend.optics.decentre_frac[1]",
        ];
        turn("bend.optics.ir_cut_pulled_frac", 0, ir_cut_pulled_frac);
        for (key, weight) in NIR.into_iter().zip(nir_weights) {
            turn(key, 0, weight);
        }
        turn("bend.optics.foliage_nir", 0, foliage_nir);
        turn("bend.optics.nir_scale", 0, nir_scale);
        if let Some(lateral_ca_frac) = lateral_ca_frac {
            for (key, shift) in CA.into_iter().zip(lateral_ca_frac) {
                turn(key, 0, shift);
            }
        }
        for (key, offset) in DECENTRE.into_iter().zip(decentre_frac) {
            turn(key, 0, offset);
        }
    }
    if let Some(SensorOverride { exposure_s }) = sensor
        && let Some(exposure_s) = exposure_s
    {
        turn("sensor.exposure_s", 0, exposure_s);
    }
    if let Some(SensorBend {
        temperature_c,
        substrate_v,
        dead_columns_per_mpix,
        hot_columns_per_mpix,
        trap_columns_per_mpix,
        trap_capacity_e,
        dead_clusters_per_mpix,
        hot_clusters_per_mpix,
    }) = sensor_bend
    {
        if let Some(temperature_c) = temperature_c {
            turn("bend.sensor.temperature_c", 0, temperature_c);
        }
        if let Some(substrate_v) = substrate_v {
            turn("bend.sensor.substrate_v", 0, substrate_v);
        }
        turn(
            "bend.sensor.dead_columns_per_mpix",
            0,
            dead_columns_per_mpix,
        );
        turn("bend.sensor.hot_columns_per_mpix", 0, hot_columns_per_mpix);
        turn(
            "bend.sensor.trap_columns_per_mpix",
            0,
            trap_columns_per_mpix,
        );
        if let Some(trap_capacity_e) = trap_capacity_e {
            turn("bend.sensor.trap_capacity_e", 0, trap_capacity_e);
        }
        turn(
            "bend.sensor.dead_clusters_per_mpix",
            0,
            dead_clusters_per_mpix,
        );
        turn(
            "bend.sensor.hot_clusters_per_mpix",
            0,
            hot_clusters_per_mpix,
        );
    }
    if let Some(RailBend {
        load_ma,
        spike_ma,
        spike_hz,
        spike_ms,
        ripple_mv,
        ripple_hz,
        source_ohm,
    }) = rail
    {
        turn("bend.rail.load_ma", 0, load_ma);
        turn("bend.rail.spike_ma", 0, spike_ma);
        turn("bend.rail.spike_hz", 0, spike_hz);
        turn("bend.rail.spike_ms", 0, spike_ms);
        turn("bend.rail.ripple_mv", 0, ripple_mv);
        turn("bend.rail.ripple_hz", 0, ripple_hz);
        if let Some(source_ohm) = source_ohm {
            turn("bend.rail.source_ohm", 0, source_ohm);
        }
    }
    if let Some(ReclockBend {
        osc_mhz,
        drift_ppm,
        drift_hz,
        ppm_per_v,
        hd_lock_px,
    }) = clock
    {
        turn("bend.clock.osc_mhz", 0, osc_mhz);
        turn("bend.clock.drift_ppm", 0, drift_ppm);
        turn("bend.clock.drift_hz", 0, drift_hz);
        turn("bend.clock.ppm_per_v", 0, ppm_per_v);
        turn("bend.clock.hd_lock_px", 0, hd_lock_px);
    }
    if let Some(MemoryBend {
        faults,
        data_faults,
        temperature_c,
        reaches_jpeg: _,
    }) = memory
    {
        for (index, fault) in (0..).zip(faults.iter_mut()) {
            let AddressFault {
                pin: _,
                kind: _,
                with: _,
                on_frac,
                switch_hz,
            } = fault;
            contact(
                ["bend.memory.faults.on_frac", "bend.memory.faults.switch_hz"],
                index,
                [on_frac, switch_hz],
                turn,
            );
        }
        for (index, fault) in (0..).zip(data_faults.iter_mut()) {
            let DataFault {
                pin: _,
                kind: _,
                with: _,
                on_frac,
                switch_hz,
            } = fault;
            contact(
                [
                    "bend.memory.data_faults.on_frac",
                    "bend.memory.data_faults.switch_hz",
                ],
                index,
                [on_frac, switch_hz],
                turn,
            );
        }
        if let Some(temperature_c) = temperature_c {
            turn("bend.memory.temperature_c", 0, temperature_c);
        }
    }
    if let Some(ResetBend {
        drop_hz,
        hold_px,
        reset_frac,
    }) = reset
    {
        turn("bend.reset.drop_hz", 0, drop_hz);
        turn("bend.reset.hold_px", 0, hold_px);
        turn("bend.reset.reset_frac", 0, reset_frac);
    }
    if let Some(SerialBend { bit_error }) = serial {
        turn("bend.serial.bit_error", 0, bit_error);
    }
    if let Some(LeakBend {
        edge: _,
        radiance,
        spread_frac,
        colour,
        nir,
    }) = leak
    {
        const COLOUR: Keys3 = [
            "bend.leak.colour[0]",
            "bend.leak.colour[1]",
            "bend.leak.colour[2]",
        ];
        turn("bend.leak.radiance", 0, radiance);
        turn("bend.leak.spread_frac", 0, spread_frac);
        for (key, value) in COLOUR.into_iter().zip(colour) {
            turn(key, 0, value);
        }
        turn("bend.leak.nir", 0, nir);
    }
    if let Some(IspOverride {
        wb: _,
        wb_tau_s,
        wb_r_gain,
        wb_b_gain,
        xyz_to_cam: _,
        tone_contrast,
        tone_toe,
        tone_shoulder,
        chroma_nr_frac,
        luma_nr_frac,
        sharpen_radius_frac,
        sharpen_gain,
        ae_target,
        ae_mode: _,
        ae_tau_s,
        cfa_phase: _,
    }) = isp
    {
        let fields = [
            ("isp.wb_tau_s", wb_tau_s),
            ("isp.wb_r_gain", wb_r_gain),
            ("isp.wb_b_gain", wb_b_gain),
            ("isp.tone_contrast", tone_contrast),
            ("isp.tone_toe", tone_toe),
            ("isp.tone_shoulder", tone_shoulder),
            ("isp.chroma_nr_frac", chroma_nr_frac),
            ("isp.luma_nr_frac", luma_nr_frac),
            ("isp.sharpen_radius_frac", sharpen_radius_frac),
            ("isp.sharpen_gain", sharpen_gain),
            ("isp.ae_target", ae_target),
            ("isp.ae_tau_s", ae_tau_s),
        ];
        for (key, value) in fields {
            if let Some(value) = value {
                turn(key, 0, value);
            }
        }
    }
}

/// Calls `turn` with a marginal contact's `on_frac` and `switch_hz`, if the fault has them.
fn contact(
    keys: [&'static str; 2],
    index: u32,
    values: [&mut Option<f64>; 2],
    turn: &mut impl FnMut(&'static str, u32, &mut f64),
) {
    for (key, value) in keys.into_iter().zip(values) {
        if let Some(value) = value {
            turn(key, index, value);
        }
    }
}

/// Which of the SDRAM's fault lists a probe is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum List {
    /// `[[bend.memory.faults]]`, the address pins.
    Address,
    /// `[[bend.memory.data_faults]]`, the data pins.
    Data,
}

/// A setting a jog can move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Control {
    /// One of the bus bend's source DIP switches.
    Sources,
    /// The bus bend's target selector.
    Target,
    /// The bus bend's gate function.
    Function,
    /// The node the bus bend's pot loads.
    PotNode,
    /// The jumper joining the bus bend's banks.
    CommonBus,
    /// The injected oscillator's waveform.
    InjectWave,
    /// The gain-modulating oscillator's waveform.
    GainWave,
    /// The pin of a memory fault's probe.
    Pin(List, usize),
    /// The rail a memory fault's pin is held to.
    Rail(List, usize),
    /// The other pin of a memory bridge.
    With(List, usize),
}

impl Control {
    /// The field's key in the range table.
    fn key(self) -> &'static str {
        match self {
            Self::Sources => "bend.bus.source_pins",
            Self::Target => "bend.bus.target",
            Self::Function => "bend.bus.function",
            Self::PotNode => "bend.bus.pot_node",
            Self::CommonBus => "bend.bus.common_bus",
            Self::InjectWave => "bend.afe.inject.wave",
            Self::GainWave => "bend.afe.gain_mod.wave",
            Self::Pin(List::Address, _) => "bend.memory.faults.pin",
            Self::Pin(List::Data, _) => "bend.memory.data_faults.pin",
            Self::Rail(List::Address, _) => "bend.memory.faults.kind",
            Self::Rail(List::Data, _) => "bend.memory.data_faults.kind",
            Self::With(List::Address, _) => "bend.memory.faults.with",
            Self::With(List::Data, _) => "bend.memory.data_faults.with",
        }
    }
}

/// The pin, kind and bridge partner of a memory fault, whichever list it is on.
type Probe = (u8, FaultKind, Option<u8>);

/// The probes of `list` in `memory`.
fn probes(memory: &MemoryBend, list: List) -> Vec<Probe> {
    match list {
        List::Address => memory
            .faults
            .iter()
            .map(|fault| (fault.pin, fault.kind, fault.with))
            .collect(),
        List::Data => memory
            .data_faults
            .iter()
            .map(|fault| (fault.pin, fault.kind, fault.with))
            .collect(),
    }
}

/// Sets probe `index` of `list` in `memory`.
fn set_probe(memory: &mut MemoryBend, list: List, index: usize, (pin, kind, with): Probe) {
    match list {
        List::Address => {
            let fault = &mut memory.faults[index];
            (fault.pin, fault.kind, fault.with) = (pin, kind, with);
        }
        List::Data => {
            let fault = &mut memory.data_faults[index];
            (fault.pin, fault.kind, fault.with) = (pin, kind, with);
        }
    }
}

/// The controls `preset` sets, each with the settings a jog may move it to.
fn controls(preset: &Preset, ranges: &Ranges) -> Vec<(Control, Vec<(String, f64)>)> {
    let mut controls = Vec::new();
    let bend = &preset.bend;
    if bend.bus.is_some() {
        controls.extend([
            Control::Sources,
            Control::Target,
            Control::Function,
            Control::PotNode,
            Control::CommonBus,
        ]);
    }
    if let Some(afe) = &bend.afe {
        if afe.inject.is_some() {
            controls.push(Control::InjectWave);
        }
        if afe.gain_mod.is_some() {
            controls.push(Control::GainWave);
        }
    }
    if let Some(memory) = &bend.memory {
        for list in [List::Address, List::Data] {
            for (index, (_, kind, _)) in probes(memory, list).into_iter().enumerate() {
                controls.push(Control::Pin(list, index));
                controls.push(if kind == FaultKind::Bridge {
                    Control::With(list, index)
                } else {
                    Control::Rail(list, index)
                });
            }
        }
    }
    controls
        .into_iter()
        .filter(|control| {
            ranges
                .get(control.key())
                .is_some_and(|range| range.motion() == Motion::Jog)
        })
        .map(|control| (control, options(control, preset, ranges)))
        .filter(|(_, options)| !options.is_empty())
        .collect()
}

/// The labels of `choices`'s settings a jog may pick, with their weights, but `current`.
fn others(choices: &Choices, current: &str) -> Vec<(String, f64)> {
    choices
        .items
        .iter()
        .filter(|item| item.label != current)
        .map(|item| (item.label.clone(), item.weight(JOG_SEVERITY)))
        .filter(|&(_, weight)| weight > 0.0)
        .collect()
}

/// The settings a jog may move `control` of `preset` to, with their weights.
fn options(control: Control, preset: &Preset, ranges: &Ranges) -> Vec<(String, f64)> {
    let choices = |key| {
        ranges
            .get(key)
            .and_then(|range| range.choices())
            .unwrap_or_else(|| panic!("the range {key:?} has no settings"))
    };
    let bend = &preset.bend;
    match control {
        Control::Sources => {
            let Some(bus) = &bend.bus else {
                return Vec::new();
            };
            // A pin's switch flips; the last one on stays on, since the bank needs a source.
            let last = match bus.source_pins[..] {
                [only] => only.to_string(),
                _ => String::new(),
            };
            others(choices(control.key()), &last)
        }
        Control::Target => bend.bus.as_ref().map_or_else(Vec::new, |bus| {
            others(choices(control.key()), &bus.target.to_string())
        }),
        Control::Function => bend.bus.as_ref().map_or_else(Vec::new, |bus| {
            others(choices(control.key()), function_label(bus.function))
        }),
        Control::PotNode => bend.bus.as_ref().map_or_else(Vec::new, |bus| {
            let node = if bus.pot_node == PotNode::S { "s" } else { "f" };
            others(choices(control.key()), node)
        }),
        Control::CommonBus => bend
            .bus
            .as_ref()
            .map_or_else(Vec::new, |bus| vec![((!bus.common_bus).to_string(), 1.0)]),
        Control::InjectWave => bend
            .afe
            .as_ref()
            .and_then(|afe| afe.inject.as_ref())
            .map_or_else(Vec::new, |inject| {
                others(choices(control.key()), wave_label(inject.wave))
            }),
        Control::GainWave => bend
            .afe
            .as_ref()
            .and_then(|afe| afe.gain_mod.as_ref())
            .map_or_else(Vec::new, |gain_mod| {
                others(choices(control.key()), wave_label(gain_mod.wave))
            }),
        Control::Pin(list, _) | Control::With(list, _) => {
            let Some(memory) = &bend.memory else {
                return Vec::new();
            };
            // A probe moves to a pin no fault of its list holds, by either end.
            let held: Vec<String> = probes(memory, list)
                .into_iter()
                .flat_map(|(pin, _, with)| [Some(pin), with])
                .flatten()
                .map(|pin| pin.to_string())
                .collect();
            others(choices(control.key()), "")
                .into_iter()
                .filter(|(label, _)| !held.contains(label))
                .collect()
        }
        Control::Rail(list, index) => {
            let Some(memory) = &bend.memory else {
                return Vec::new();
            };
            match probes(memory, list).get(index) {
                Some((_, FaultKind::Low, _)) => vec![("high".to_owned(), 1.0)],
                Some((_, FaultKind::High, _)) => vec![("low".to_owned(), 1.0)],
                _ => Vec::new(),
            }
        }
    }
}

/// The file's name of a gate function.
fn function_label(function: Function) -> &'static str {
    match function {
        Function::Bypass => "bypass",
        Function::Invert => "invert",
        Function::Divide => "divide",
    }
}

/// The file's name of a waveform.
fn wave_label(wave: Wave) -> &'static str {
    match wave {
        Wave::Sine => "sine",
        Wave::Square => "square",
        Wave::Saw => "saw",
        Wave::Noise => "noise",
    }
}

/// Parses a waveform's name.
fn wave(label: &str) -> Wave {
    match label {
        "sine" => Wave::Sine,
        "saw" => Wave::Saw,
        "noise" => Wave::Noise,
        _ => Wave::Square,
    }
}

/// Parses a pin number the range table wrote.
///
/// # Panics
///
/// Panics if the label is no pin number: the table and the jog disagree, a bug.
fn pin(label: &str) -> u8 {
    label
        .parse()
        .unwrap_or_else(|_| panic!("the range table's pin {label:?} does not parse"))
}

/// Applies one jog to `preset`: one control, moved to another setting.
fn jog(preset: &mut Preset, ranges: &Ranges, rng: &mut Pcg32) {
    let controls = controls(preset, ranges);
    if controls.is_empty() {
        return;
    }
    let pick = ((unit(rng) * controls.len() as f64) as usize).min(controls.len() - 1);
    let (control, options) = &controls[pick];
    let total: f64 = options.iter().map(|&(_, weight)| weight).sum();
    let mut target = unit(rng) * total;
    let mut label = options[options.len() - 1].0.as_str();
    for (option, weight) in options {
        if target < *weight {
            label = option;
            break;
        }
        target -= weight;
    }
    set(preset, *control, label);
}

/// Moves `control` of `preset` to the setting `label`.
///
/// # Panics
///
/// Panics if `label` does not parse as the control's setting: a bug.
fn set(preset: &mut Preset, control: Control, label: &str) {
    let bend = &mut preset.bend;
    match control {
        Control::Sources => {
            if let Some(bus) = &mut bend.bus {
                let pin = pin(label);
                if let Some(at) = bus.source_pins.iter().position(|&p| p == pin) {
                    bus.source_pins.remove(at);
                } else {
                    bus.source_pins.push(pin);
                    bus.source_pins.sort_unstable_by(|a, b| b.cmp(a));
                }
            }
        }
        Control::Target => {
            if let Some(bus) = &mut bend.bus {
                bus.target = label.parse::<Target>().unwrap_or_else(|_| {
                    panic!("the range table's target {label:?} does not parse")
                });
            }
        }
        Control::Function => {
            if let Some(bus) = &mut bend.bus {
                bus.function = match label {
                    "invert" => Function::Invert,
                    "divide" => Function::Divide,
                    _ => Function::Bypass,
                };
            }
        }
        Control::PotNode => {
            if let Some(bus) = &mut bend.bus {
                bus.pot_node = if label == "s" { PotNode::S } else { PotNode::F };
            }
        }
        Control::CommonBus => {
            if let Some(bus) = &mut bend.bus {
                bus.common_bus = label == "true";
            }
        }
        Control::InjectWave => {
            if let Some(inject) = bend.afe.as_mut().and_then(|afe| afe.inject.as_mut()) {
                inject.wave = wave(label);
            }
        }
        Control::GainWave => {
            if let Some(gain_mod) = bend.afe.as_mut().and_then(|afe| afe.gain_mod.as_mut()) {
                gain_mod.wave = wave(label);
            }
        }
        Control::Pin(list, index) | Control::With(list, index) | Control::Rail(list, index) => {
            let Some(memory) = &mut bend.memory else {
                return;
            };
            let Some(&(old_pin, kind, with)) = probes(memory, list).get(index) else {
                return;
            };
            let probe = match control {
                Control::Pin(..) => (pin(label), kind, with),
                Control::With(..) => (old_pin, kind, Some(pin(label))),
                _ => {
                    let kind = if label == "high" {
                        FaultKind::High
                    } else {
                        FaultKind::Low
                    };
                    (old_pin, kind, with)
                }
            };
            set_probe(memory, list, index, probe);
        }
    }
}
