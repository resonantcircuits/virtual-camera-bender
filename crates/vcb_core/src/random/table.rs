//! The range table: one [`Range`] for every field the roller and the panels reach.
//!
//! Each section's ranges are built from a destructured value of the section's struct,
//! with every field named, so a field added to a section fails to compile here until
//! it has a range (an unused binding fails the lint gate). The bounds and scales are
//! the app's knobs; the clean and destroyed ends come from the shipped presets and the
//! tuning notes (`docs/research/*tuning*`): where a bend's look starts on the sample
//! and where it buries the scene. Stage 23f tunes them by eye.

use std::slice;

use crate::Camera;
use crate::afe::{GainMod, Inject, Wave};
use crate::bus::{Function, PotNode, Target};
use crate::codec::Quality;
use crate::isp::{AeMode, WbMode};
use crate::math;
use crate::preset::{
    AddressFault, AfeBend, BusBend, ClockBend, DataFault, Drift, Edge, FaultKind, IspOverride,
    LeakBend, MemoryBend, OpticsBend, RailBend, ReclockBend, ResetBend, SensorBend, SensorOverride,
    SerialBend,
};
use crate::random::range::{Choice, Choices, Kind, Number, Range, Scale, Switch};
use crate::random::{Family, Section};

/// Source pins the bus bend's DIP switch reaches, `D2` to `D11` (the bend's schematic).
const BUS_SOURCES: [u8; 10] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

/// Target pins the bus bend's selector reaches, `D4` to `D11` (the bend's schematic).
const BUS_TARGETS: [u8; 8] = [4, 5, 6, 7, 8, 9, 10, 11];

/// Half width, in pins, of the triangular weight around an ordinal range's favoured pin.
///
/// A pin this far from the favoured one has only the floor weight; 3 keeps neighbours
/// likely, so a roll varies around the favoured pin instead of always taking it.
const PIN_SPREAD: f64 = 3.0;

/// Weight every pin of an ordinal range keeps however far it lies from the favoured one.
///
/// Small, so that any pin of the bank can turn up now and then.
const PIN_FLOOR: f64 = 0.05;

/// Why a soldered part holds still during a take.
const SOLDERED: &str = "a component soldered into the bend, not a knob";

/// Why the sensor's defects hold still.
const DEFECTS: &str = "the unit's defects, fixed in the sensor";

/// Why the scene's near-infrared estimate holds still.
const NIR_ESTIMATE: &str = "how the scene's near infrared is estimated, not a part of the camera";

/// Why the processor's settings hold still.
const FIRMWARE: &str = "a setting of the processor's firmware, which no hand reaches during a take";

/// The ranges of the `[drift]` section's fields: how far, how fast and how often the hands move.
///
/// [`roll_drift`](crate::random::roll_drift) rolls a section within them and the app's
/// drift knobs read their bounds. `wander_frac` and `speed_hz` follow the severity like
/// a bend's strength.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriftRanges {
    /// `[drift] wander_frac`, a fraction of each knob's working span.
    pub wander_frac: Number,
    /// `[drift] speed_hz`, in hertz.
    pub speed_hz: Number,
    /// `[drift] jog_hz`, in hertz.
    pub jog_hz: Number,
}

/// The ranges of every field the roller reaches, for one camera.
///
/// Most ranges are constants; a few follow the camera: the substrate bias knob turns
/// either way from its nominal bias, the bus and memory pins are those its ADC and
/// SDRAM have, and fields that replace a camera value default to that value.
///
/// # Examples
///
/// ```
/// use vcb_core::Camera;
/// use vcb_core::random::{Ranges, Section};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// # let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
/// let camera: Camera = toml::from_str(&std::fs::read_to_string(format!("{root}/cameras/a520.toml"))?)?;
/// let ranges = Ranges::new(&camera);
/// let rail: Vec<&str> = ranges.section(Section::Rail).map(|range| range.key()).collect();
/// assert!(rail.contains(&"bend.rail.ripple_mv"));
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Ranges {
    ranges: Vec<Range>,
    drift: DriftRanges,
}

impl Ranges {
    /// Builds the table for `camera`.
    #[must_use]
    pub fn new(camera: &Camera) -> Self {
        let mut ranges = Vec::with_capacity(128);
        bus(camera, &mut Rows::new(&mut ranges, Section::Bus));
        clocks(camera, &mut Rows::new(&mut ranges, Section::Clocks));
        afe(&mut Rows::new(&mut ranges, Section::Afe));
        optics(camera, &mut Rows::new(&mut ranges, Section::Optics));
        sensor(camera, &mut Rows::new(&mut ranges, Section::Sensor));
        rail(camera, &mut Rows::new(&mut ranges, Section::Rail));
        clock(camera, &mut Rows::new(&mut ranges, Section::Clock));
        memory(camera, &mut Rows::new(&mut ranges, Section::Memory));
        reset(&mut Rows::new(&mut ranges, Section::Reset));
        serial(&mut Rows::new(&mut ranges, Section::Serial));
        leak(&mut Rows::new(&mut ranges, Section::Leak));
        processor(camera, &mut Rows::new(&mut ranges, Section::Processor));
        Self {
            ranges,
            drift: drift(),
        }
    }

    /// Returns the range of the field `key`, such as `"bend.rail.load_ma"`, if there is one.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Range> {
        self.ranges.iter().find(|range| range.key() == key)
    }

    /// Returns the ranges of the `[drift]` section, which lies outside the roller's sections.
    #[must_use]
    pub fn drift(&self) -> &DriftRanges {
        &self.drift
    }

    /// Returns every range, section by section in [`Section::ALL`]'s order.
    pub fn iter(&self) -> slice::Iter<'_, Range> {
        self.ranges.iter()
    }

    /// Returns the ranges of the fields of `section`.
    pub fn section(&self, section: Section) -> impl Iterator<Item = &Range> {
        self.ranges
            .iter()
            .filter(move |range| range.section() == section)
    }

    /// Returns the ranges of the fields of every section of `family`.
    pub fn family(&self, family: Family) -> impl Iterator<Item = &Range> {
        self.ranges
            .iter()
            .filter(move |range| range.section().family() == family)
    }

    /// Returns the number of ranges.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    /// Returns whether the table is empty, which it never is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Returns the numeric range of `key`.
    ///
    /// # Panics
    ///
    /// Panics if `key` has no numeric range: a roller asking for one is a bug.
    pub(crate) fn number(&self, key: &str) -> &Number {
        self.get(key)
            .and_then(Range::number)
            .unwrap_or_else(|| panic!("the range table has no numeric range {key:?}"))
    }

    /// Returns the settings of `key`.
    ///
    /// # Panics
    ///
    /// Panics if `key` has no settings: a roller asking for them is a bug.
    pub(crate) fn choices(&self, key: &str) -> &Choices {
        self.get(key)
            .and_then(Range::choices)
            .unwrap_or_else(|| panic!("the range table has no settings {key:?}"))
    }

    /// Returns the switch of `key`.
    ///
    /// # Panics
    ///
    /// Panics if `key` has no switch: a roller asking for one is a bug.
    pub(crate) fn switch(&self, key: &str) -> &Switch {
        self.get(key)
            .and_then(Range::switch)
            .unwrap_or_else(|| panic!("the range table has no switch {key:?}"))
    }
}

impl<'a> IntoIterator for &'a Ranges {
    type Item = &'a Range;
    type IntoIter = slice::Iter<'a, Range>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// The rows of one section as the table is built.
struct Rows<'a> {
    ranges: &'a mut Vec<Range>,
    section: Section,
}

impl<'a> Rows<'a> {
    fn new(ranges: &'a mut Vec<Range>, section: Section) -> Self {
        Self { ranges, section }
    }

    /// Adds the numeric range of `key` in `unit`.
    fn number(&mut self, key: &'static str, unit: &'static str, number: Number) {
        let range = Range::new(key, self.section, unit, Kind::Number(number));
        self.ranges.push(range);
    }

    /// Adds the settings of `key`.
    fn choices(&mut self, key: &'static str, choices: Choices) {
        let range = Range::new(key, self.section, "", Kind::Choices(choices));
        self.ranges.push(range);
    }

    /// Adds the switch of `key`, on with a chance from `chance[0]` to `chance[1]`.
    fn switch(&mut self, key: &'static str, default: bool, chance: [f64; 2]) {
        let switch = Switch {
            default,
            clean: chance[0],
            destroyed: chance[1],
        };
        self.ranges
            .push(Range::new(key, self.section, "", Kind::Switch(switch)));
    }

    /// Fixes each field of `keys` in this section during a take, for `reason`.
    ///
    /// # Panics
    ///
    /// Panics if the section has no such field: the table names its own keys.
    fn hold(&mut self, keys: &[&str], reason: &'static str) {
        for key in keys {
            let section = self.section;
            self.ranges
                .iter_mut()
                .find(|range| range.section() == section && range.key() == *key)
                .unwrap_or_else(|| panic!("the {section} section has no range {key:?}"))
                .hold(reason);
        }
    }

    /// Fixes every field of this section during a take, for `reason`.
    fn hold_all(&mut self, reason: &'static str) {
        let section = self.section;
        for range in self
            .ranges
            .iter_mut()
            .filter(|range| range.section() == section)
        {
            range.hold(reason);
        }
    }
}

/// A linear range.
const fn linear(min: f64, max: f64, clean: f64, destroyed: f64, default: f64) -> Number {
    Number {
        min,
        max,
        scale: Scale::Linear,
        clean,
        destroyed,
        default,
    }
}

/// A logarithmic range `[min, max, smallest]`, its knob showing `smallest` as the lowest positive value.
const fn log(range: [f64; 3], clean: f64, destroyed: f64, default: f64) -> Number {
    let [min, max, smallest] = range;
    Number {
        min,
        max,
        scale: Scale::Log { smallest },
        clean,
        destroyed,
        default,
    }
}

/// A range the roller leaves at its default: its clean and destroyed ends are the default.
const fn fixed(min: f64, max: f64, scale: Scale, default: f64) -> Number {
    Number {
        min,
        max,
        scale,
        clean: default,
        destroyed: default,
        default,
    }
}

/// Settings `(label, clean weight, destroyed weight)` of which a roll picks one.
fn settings(items: &[(&str, f64, f64)], default: &str) -> Choices {
    let items: Vec<Choice> = items
        .iter()
        .map(|&(label, clean, destroyed)| Choice {
            label: label.to_owned(),
            clean,
            destroyed,
        })
        .collect();
    let default = items.iter().position(|item| item.label == default);
    Choices {
        items,
        default,
        clean_count: 1,
        destroyed_count: 1,
    }
}

/// Pins weighted around `favoured[0]` at severity 0 and `favoured[1]` at 1, labelled by `label`.
///
/// Each pin's weight is a triangle of half width [`PIN_SPREAD`] around the favoured
/// pin, at least [`PIN_FLOOR`]; `eligible` zeroes the pins that carry nothing.
fn ordinal(
    pins: &[u8],
    label: impl Fn(u8) -> String,
    favoured: [f64; 2],
    eligible: impl Fn(u8) -> bool,
) -> Vec<Choice> {
    let weight = |pin: u8, centre: f64| {
        let distance = (f64::from(pin) - centre).abs();
        (1.0 - distance / PIN_SPREAD).max(PIN_FLOOR)
    };
    pins.iter()
        .map(|&pin| {
            let (clean, destroyed) = if eligible(pin) {
                (weight(pin, favoured[0]), weight(pin, favoured[1]))
            } else {
                (0.0, 0.0)
            };
            Choice {
                label: label(pin),
                clean,
                destroyed,
            }
        })
        .collect()
}

/// A list of pins of which a roll picks from `count[0]` at severity 0 to `count[1]` at 1.
fn pins(items: Vec<Choice>, default: Option<String>, count: [usize; 2]) -> Choices {
    Choices {
        default: default.and_then(|label| items.iter().position(|item| item.label == label)),
        items,
        clean_count: count[0],
        destroyed_count: count[1],
    }
}

/// The panel's fresh bus wiring: `D10` and `D9` through 1 µF and 50 Ω onto `D11`.
///
/// The section has required fields, so a required field's default is what a fresh
/// panel shows; the optional ones keep the file's defaults.
fn fresh_bus() -> BusBend {
    BusBend {
        source_pins: vec![10, 9],
        target: Target::Pin(11),
        function: Function::Bypass,
        cap_uf: 1.0,
        pot_kohm: 0.05,
        pot_node: PotNode::F,
        series_ohm: 0.0,
        common_bus: false,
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

fn bus(camera: &Camera, rows: &mut Rows<'_>) {
    let BusBend {
        source_pins,
        target,
        function,
        cap_uf,
        pot_kohm,
        pot_node,
        series_ohm,
        common_bus,
    } = fresh_bus();
    let bits = camera.adc.bits;
    let sources: Vec<u8> = BUS_SOURCES.into_iter().filter(|&pin| pin < bits).collect();
    let targets: Vec<u8> = BUS_TARGETS.into_iter().filter(|&pin| pin < bits).collect();
    let top = f64::from(bits.saturating_sub(1));
    // Sources climb from the middle bits to the high ones, whose edges draw the bend's
    // contours, and grow in number; the bridge loads them as much as the target, so they
    // stay a few bits below the top.
    let items = ordinal(
        &sources,
        |pin| pin.to_string(),
        [top - 5.0, top - 2.0],
        |_| true,
    );
    let default = source_pins.first().map(u8::to_string);
    rows.choices("bend.bus.source_pins", pins(items, default, [1, 2]));
    // The target bit sets the strength: D4 and D5 fold a few codes into the noise, D6 to
    // D8 draw speckle and contours over a photograph, D10 and D11 rewrite the frame.
    let ground = Choice {
        label: Target::Gnd.to_string(),
        clean: 0.0,
        destroyed: 0.15,
    };
    let label = |pin| Target::Pin(pin).to_string();
    let mut items = vec![ground];
    items.extend(ordinal(&targets, label, [top - 5.0, top], |_| true));
    rows.choices(
        "bend.bus.target",
        pins(items, Some(target.to_string()), [1, 1]),
    );
    // The divider toggles on every edge of its sources, sensor noise included, and
    // speckles the frame at any pot: the rarest function.
    let functions = [
        ("bypass", 0.8, 0.55),
        ("invert", 0.12, 0.3),
        ("divide", 0.08, 0.15),
    ];
    rows.choices(
        "bend.bus.function",
        settings(&functions, function_label(function)),
    );
    // 1 µF follows a line's mean and flips the sky as one; 10 nF grades with its brightness.
    rows.number(
        "bend.bus.cap_uf",
        "µF",
        log([0.001, 100.0, 0.001], 1.0, 0.01, cap_uf),
    );
    // A high pot leaves the bus clean; at tens of ohms it rewrites the bits. The bridge
    // loads every pin it joins, so the highest of them sets the damage: at 0.3 kOhm a
    // bridge reaching D9 or D10 turns the frame to coloured speckle.
    rows.number(
        "bend.bus.pot_kohm",
        "kΩ",
        log([0.0, 1.0, 0.001], 0.8, 0.3, pot_kohm),
    );
    let node = if pot_node == PotNode::S { "s" } else { "f" };
    rows.choices(
        "bend.bus.pot_node",
        settings(&[("f", 0.8, 0.5), ("s", 0.2, 0.5)], node),
    );
    // From about 100 Ω the patch resistors isolate the pins and the frame reads clean.
    let series = log([0.0, 100_000.0, 1.0], 80.0, 20.0, series_ohm);
    rows.number("bend.bus.series_ohm", "Ω", series);
    rows.switch("bend.bus.common_bus", common_bus, [0.0, 0.2]);
    // The pot is the bend's knob and the DIP switches, selectors and jumper its switches;
    // the capacitor and the patch resistors are soldered in.
    rows.hold(&["bend.bus.cap_uf", "bend.bus.series_ohm"], SOLDERED);
}

fn clocks(camera: &Camera, rows: &mut Rows<'_>) {
    let ClockBend {
        cte,
        v_pulse_drop_hz,
        v_stall_lines,
        h_glitch_hz,
        h_shift_frac,
    } = ClockBend::default();
    // 200 ppm tints the frame pink, 1000 ppm turns it magenta, 0.5 % smears it in a
    // magenta melt; 1 % melts the sample's tree (a520-a540-melt).
    let loss = Number {
        min: 0.9,
        max: 1.0 - 1e-7,
        scale: Scale::LogLoss { smallest: 1e-7 },
        clean: 0.9998,
        destroyed: 0.995,
        default: cte.unwrap_or(camera.sensor.cte),
    };
    rows.number("bend.clocks.cte", "", loss);
    // About five faults a still frame at 20 Hz; 50 Hz stripes the frame all over, and 25 Hz
    // leaves a wrecked roll's other bends something to show.
    let rate = [0.0, 1000.0, 0.01];
    rows.number(
        "bend.clocks.v_pulse_drop_hz",
        "Hz",
        log(rate, 3.0, 25.0, v_pulse_drop_hz),
    );
    let stall = log([1.0, 500.0, 1.0], 4.0, 30.0, v_stall_lines);
    rows.number("bend.clocks.v_stall_lines", "lines", stall);
    // A few bands at 30 Hz, twenty at 100 Hz (a520-a530-warp), busy past 120 Hz.
    rows.number(
        "bend.clocks.h_glitch_hz",
        "Hz",
        log(rate, 15.0, 120.0, h_glitch_hz),
    );
    rows.number(
        "bend.clocks.h_shift_frac",
        "",
        linear(0.0, 1.0, 0.04, 0.3, h_shift_frac),
    );
}

/// The panel's fresh oscillators: a 1.2 kHz square of 50 mV injected, a 60 Hz sine on the gain.
///
/// Both blocks have required fields, so a required field's default is what a fresh
/// panel shows.
fn fresh_oscillators() -> (Inject, GainMod) {
    let inject = Inject {
        wave: Wave::Square,
        freq_hz: 1200.0,
        amplitude_v: 0.05,
        phase_skew: 0.0,
    };
    let gain_mod = GainMod {
        wave: Wave::Sine,
        freq_hz: 60.0,
        depth: 0.2,
        phase_skew: 0.0,
    };
    (inject, gain_mod)
}

/// The waveforms with their weights, `default` the fresh panel's.
fn waves(default: Wave) -> Choices {
    let default = match default {
        Wave::Sine => "sine",
        Wave::Square => "square",
        Wave::Saw => "saw",
        Wave::Noise => "noise",
    };
    let items = [
        ("sine", 0.35, 0.25),
        ("square", 0.35, 0.35),
        ("saw", 0.15, 0.2),
        ("noise", 0.15, 0.2),
    ];
    settings(&items, default)
}

fn afe(rows: &mut Rows<'_>) {
    let AfeBend {
        inject,
        gain_mod,
        cds_lag_px,
        cds_mix,
    } = AfeBend::default();
    let (fresh_inject, fresh_gain) = fresh_oscillators();
    let Inject {
        wave,
        freq_hz,
        amplitude_v,
        phase_skew,
    } = inject.unwrap_or(fresh_inject);
    // The knob stops at 1 MHz, too low: a carrier near half the 27 MHz pixel clock gives
    // the colour moire (a520-carrier-clash), so the range reaches past the pixel clock.
    // The frequency sets the bands' spacing, not the damage: the roller draws it freely.
    let hertz = [1.0, 3e7, 1.0];
    let skew = |default| linear(-0.5, 0.5, 0.0, 0.05, default);
    rows.choices("bend.afe.inject.wave", waves(wave));
    rows.number(
        "bend.afe.inject.freq_hz",
        "Hz",
        log(hertz, 30.0, 2e5, freq_hz),
    );
    // 30 mV soft bands, 100 mV black troughs, 300 mV a barcode (a520-ground-loop).
    let amplitude = log([0.0, 1.0, 0.0005], 0.01, 0.05, amplitude_v);
    rows.number("bend.afe.inject.amplitude_v", "V", amplitude);
    rows.number(
        "bend.afe.inject.phase_skew",
        "cycles/line",
        skew(phase_skew),
    );
    let GainMod {
        wave,
        freq_hz,
        depth,
        phase_skew,
    } = gain_mod.unwrap_or(fresh_gain);
    rows.choices("bend.afe.gain_mod.wave", waves(wave));
    rows.number(
        "bend.afe.gain_mod.freq_hz",
        "Hz",
        log(hertz, 30.0, 2e5, freq_hz),
    );
    rows.number(
        "bend.afe.gain_mod.depth",
        "",
        linear(0.0, 1.0, 0.12, 0.4, depth),
    );
    rows.number(
        "bend.afe.gain_mod.phase_skew",
        "cycles/line",
        skew(phase_skew),
    );
    // 6 periods a fine relief, 16 a broad one (a520-reset-ghost); odd lags flood green.
    rows.number(
        "bend.afe.cds_lag_px",
        "px",
        linear(0.0, 32.0, 4.0, 16.0, cds_lag_px),
    );
    rows.number("bend.afe.cds_mix", "", linear(0.0, 1.0, 0.4, 0.9, cds_mix));
    // The lag is a capacitor on the clamp's timing line, read in whole pixel periods: a
    // hand on it would click the reset sample between the mosaic's colours, the frame
    // flooding green and back, a strobe rather than a drift. The mix is the knob.
    rows.hold(
        &["bend.afe.cds_lag_px"],
        "a capacitor on the clamp's timing line, read in whole pixel periods",
    );
}

fn optics(camera: &Camera, rows: &mut Rows<'_>) {
    let OpticsBend {
        ir_cut_pulled_frac,
        nir_weights,
        foliage_nir,
        nir_scale,
        lateral_ca_frac,
        decentre_frac,
    } = OpticsBend::default();
    // A quarter pulled leaves a soft pink boundary; fully off, the full-spectrum look.
    let pulled = linear(0.0, 1.0, 0.25, 1.0, ir_cut_pulled_frac);
    rows.number("bend.optics.ir_cut_pulled_frac", "", pulled);
    let channels = [
        "bend.optics.nir_weights[0]",
        "bend.optics.nir_weights[1]",
        "bend.optics.nir_weights[2]",
    ];
    for (key, weight) in channels.into_iter().zip(nir_weights) {
        rows.number(key, "", fixed(0.0, 1.0, Scale::Linear, weight));
    }
    // 3 the full-spectrum presets' foliage, 8 the chlorophyll preset's.
    rows.number(
        "bend.optics.foliage_nir",
        "",
        linear(0.0, 8.0, 0.0, 6.0, foliage_nir),
    );
    rows.number(
        "bend.optics.nir_scale",
        "",
        linear(0.0, 4.0, 1.0, 1.8, nir_scale),
    );
    // 0.008 of the half diagonal is a fringe of a pixel or two on a 300-pixel thumbnail,
    // the least that shows there; 0.02, the knob's end, tears colour at the frame's edges.
    // The knob turns 2 % either way, a lens with an element missing; the core accepts 5 %.
    let [red, blue] = lateral_ca_frac.unwrap_or(camera.lens.lateral_ca_frac);
    let ca = |clean, destroyed, default| linear(-0.02, 0.02, clean, destroyed, default);
    rows.number("bend.optics.lateral_ca_frac[0]", "", ca(0.008, 0.02, red));
    rows.number(
        "bend.optics.lateral_ca_frac[1]",
        "",
        ca(-0.008, -0.02, blue),
    );
    let axes = [
        "bend.optics.decentre_frac[0]",
        "bend.optics.decentre_frac[1]",
    ];
    for (key, offset) in axes.into_iter().zip(decentre_frac) {
        rows.number(key, "", linear(-1.0, 1.0, 0.25, 0.6, offset));
    }
    // A finger slides the filter and presses the loose element off its axis.
    rows.hold(
        &[
            "bend.optics.nir_weights[0]",
            "bend.optics.nir_weights[1]",
            "bend.optics.nir_weights[2]",
            "bend.optics.foliage_nir",
            "bend.optics.nir_scale",
        ],
        NIR_ESTIMATE,
    );
    rows.hold(
        &[
            "bend.optics.lateral_ca_frac[0]",
            "bend.optics.lateral_ca_frac[1]",
        ],
        "the glass's colour error, a property of the lens",
    );
}

fn sensor(camera: &Camera, rows: &mut Rows<'_>) {
    let SensorOverride { exposure_s } = SensorOverride::default();
    let SensorBend {
        temperature_c,
        substrate_v,
        dead_columns_per_mpix,
        hot_columns_per_mpix,
        trap_columns_per_mpix,
        trap_capacity_e,
        dead_clusters_per_mpix,
        hot_clusters_per_mpix,
    } = SensorBend::default();
    // Three stops over the daylight exposure blooms a lowered bias (a520-substrate, 3.3);
    // four whites the frame out. A daylight scene whites out half its frame two stops
    // over, so the destroyed end stops there.
    let exposure = exposure_s.unwrap_or(camera.still.exposure_s);
    let time = log([1e-4, 1.0, 1e-4], exposure, exposure * 4.0, exposure);
    rows.number("sensor.exposure_s", "s", time);
    // On a 300-pixel thumbnail the grain first shows at 117 °C and is heavy at 123 °C,
    // which leaves the scene; the knob stops at 120 °C, the range reaches the model's
    // 150 °C, since 130 °C buries the scene in grain.
    let temperature = temperature_c.unwrap_or(camera.sensor.reference_temp_c);
    let heat = linear(-20.0, 150.0, 117.0, 123.0, temperature);
    rows.number("bend.sensor.temperature_c", "°C", heat);
    // The knob turns 4 V either way of the nominal bias; raised, the well shrinks and
    // clips flat, then violet (stage 18's round SB3): from 2.6 V up the highlights clip
    // pink on a thumbnail, at 3.5 V the bright half of the frame is flat, and with a hot
    // sensor's dark charge in the shrunken well 4 V darkens the whole frame.
    let v = substrate_v.unwrap_or(camera.sensor.substrate_v);
    let bias = linear((v - 4.0).max(0.0), v + 4.0, v + 2.6, v + 3.5, v);
    rows.number("bend.sensor.substrate_v", "V", bias);
    // About one column a megapixel reads as a damaged sensor (stage 22b); clusters show on
    // a thumbnail from about ten a megapixel. The knob shows none, then 0.1 upward:
    // below, a native sensor holds less than one defect.
    let density = |clean, destroyed, default| log([0.0, 100.0, 0.1], clean, destroyed, default);
    let per = "/Mpx";
    rows.number(
        "bend.sensor.dead_columns_per_mpix",
        per,
        density(1.5, 4.0, dead_columns_per_mpix),
    );
    rows.number(
        "bend.sensor.hot_columns_per_mpix",
        per,
        density(1.2, 3.0, hot_columns_per_mpix),
    );
    rows.number(
        "bend.sensor.trap_columns_per_mpix",
        per,
        density(2.5, 5.0, trap_columns_per_mpix),
    );
    // From a trap only a deep shadow feels, 10 e, to the core's limit.
    let capacity = log(
        [10.0, 150_000.0, 10.0],
        4000.0,
        12_000.0,
        trap_capacity_e.unwrap_or(500.0),
    );
    rows.number("bend.sensor.trap_capacity_e", "e", capacity);
    rows.number(
        "bend.sensor.dead_clusters_per_mpix",
        per,
        density(12.0, 30.0, dead_clusters_per_mpix),
    );
    rows.number(
        "bend.sensor.hot_clusters_per_mpix",
        per,
        density(8.0, 20.0, hot_clusters_per_mpix),
    );
    // The heat gun's distance and the bias pot move; the exposure is the photographer's.
    rows.hold(
        &["sensor.exposure_s"],
        "the photographer's exposure setting, not a bend",
    );
    rows.hold(
        &[
            "bend.sensor.dead_columns_per_mpix",
            "bend.sensor.hot_columns_per_mpix",
            "bend.sensor.trap_columns_per_mpix",
            "bend.sensor.trap_capacity_e",
            "bend.sensor.dead_clusters_per_mpix",
            "bend.sensor.hot_clusters_per_mpix",
        ],
        DEFECTS,
    );
}

fn rail(camera: &Camera, rows: &mut Rows<'_>) {
    let RailBend {
        load_ma,
        spike_ma,
        spike_hz,
        spike_ms,
        ripple_mv,
        ripple_hz,
        source_ohm,
    } = RailBend::default();
    let current = [0.0, 5000.0, 1.0];
    // The rail's 3.3 V less the sag and the ripple's trough sets the look: soft bands
    // above the AFE's 2.7 V lockout, a dark lockout bar at each trough below it, a dead
    // frame below the processor's 2.4 V. The ends take the trough from 2.70 V to 2.54 V,
    // a thin bar to a third of the frame in bars; the roller keeps the spikes above the
    // brownout.
    rows.number(
        "bend.rail.load_ma",
        "mA",
        log(current, 148.0, 177.0, load_ma),
    );
    // 133 mA spikes take a falling rail through the lockout (a520-dying-battery).
    rows.number(
        "bend.rail.spike_ma",
        "mA",
        log(current, 60.0, 120.0, spike_ma),
    );
    rows.number(
        "bend.rail.spike_hz",
        "Hz",
        log([0.0, 100.0, 0.01], 10.0, 50.0, spike_hz),
    );
    rows.number(
        "bend.rail.spike_ms",
        "ms",
        log([0.01, 100.0, 0.01], 0.6, 4.0, spike_ms),
    );
    rows.number(
        "bend.rail.ripple_mv",
        "mV",
        log([0.0, 1000.0, 0.1], 380.0, 440.0, ripple_mv),
    );
    // From 5 Hz a still frame of 0.23 s holds at least one trough.
    rows.number(
        "bend.rail.ripple_hz",
        "Hz",
        log([1.0, 1e5, 1.0], 5.0, 30.0, ripple_hz),
    );
    let source = source_ohm.unwrap_or(camera.power.source_ohm);
    rows.number(
        "bend.rail.source_ohm",
        "Ω",
        log([0.01, 100.0, 0.01], 1.5, 1.8, source),
    );
}

fn clock(camera: &Camera, rows: &mut Rows<'_>) {
    let nominal = camera.still.pixel_clock_hz * 1e-6;
    let ReclockBend {
        osc_mhz,
        drift_ppm,
        drift_hz,
        ppm_per_v,
        hd_lock_px,
    } = ReclockBend::new(nominal);
    // A token detune of a few ppm holds with drift (a520-loose-sync); a steady 0.05 %
    // shears a still past reading. The roller interpolates the detune in parts per
    // million on a logarithmic scale between these two ends, either way of nominal.
    let detune = linear(
        9.0,
        54.0,
        nominal * (1.0 + 2e-6),
        nominal * (1.0 + 4e-5),
        osc_mhz,
    );
    rows.number("bend.clock.osc_mhz", "MHz", detune);
    // Free-running, the line counter adds up the slip: 15 ppm bands the frame with colour
    // phase, 100 ppm wobbles it, 250 ppm leans it behind a wedge of blanking, and from
    // about 400 ppm the wedge covers most of the frame. Held by a
    // window, the slip per line against the window decides instead: a still line of 3564
    // periods slips 2.1 pixels at 600 ppm, which a 1.5-pixel window holds part of the
    // time (a520-loose-sync); 1200 ppm in half a pixel rolls (a520-reclock-roll). The
    // roller sizes a held drift from the window (`tuning::LOCK_SLIP`).
    let drift = log([0.0, 10_000.0, 1.0], 10.0, 250.0, drift_ppm);
    rows.number("bend.clock.drift_ppm", "ppm", drift);
    // A fast wander snaps a held picture back within a few lines; a slow one tears it.
    rows.number(
        "bend.clock.drift_hz",
        "Hz",
        log([0.01, 10.0, 0.01], 9.0, 3.0, drift_hz),
    );
    let supply = fixed(-5000.0, 5000.0, Scale::Linear, ppm_per_v);
    rows.number("bend.clock.ppm_per_v", "ppm/V", supply);
    // A window wider than the slip holds the picture; under a pixel it lets go.
    let window = log([0.0, 1000.0, 0.1], 1.6, 0.6, hd_lock_px);
    rows.number("bend.clock.hd_lock_px", "px", window);
    // The oscillator's trimmer moves; its part and the processor's window do not.
    rows.hold(
        &["bend.clock.ppm_per_v"],
        "the oscillator part's supply sensitivity, a property of the part",
    );
    rows.hold(
        &["bend.clock.hd_lock_px"],
        "the processor's line-start window, set by its firmware",
    );
}

/// The file's name of a fault kind.
fn kind_label(kind: FaultKind) -> &'static str {
    match kind {
        FaultKind::Low => "low",
        FaultKind::High => "high",
        FaultKind::Bridge => "bridge",
    }
}

/// The ranges of one fault list (`bend.memory.faults` or `.data_faults`) over `pins`.
///
/// `items` weights the pins; `count` is how many a roll faults from severity 0 to 1;
/// `fresh` is the panel's fresh fault, whose fields give the defaults.
struct FaultList {
    keys: [&'static str; 5],
    items: Vec<Choice>,
    count: [usize; 2],
    fresh: (u8, FaultKind, Option<u8>, Option<f64>, Option<f64>),
}

fn fault_list(rows: &mut Rows<'_>, list: FaultList) {
    let FaultList {
        keys,
        items,
        count,
        fresh,
    } = list;
    let (pin, kind, with, on_frac, switch_hz) = fresh;
    let kinds = [
        ("low", 0.4, 0.35),
        ("high", 0.45, 0.4),
        ("bridge", 0.15, 0.25),
    ];
    rows.choices(keys[0], pins(items.clone(), Some(pin.to_string()), count));
    rows.choices(keys[1], settings(&kinds, kind_label(kind)));
    rows.choices(
        keys[2],
        pins(items, with.map(|with| with.to_string()), [1, 1]),
    );
    // 30 % at a few hertz tears a still into a few bands (a520-s9000-tear); from a few
    // tens of hertz the bands between the tears turn to power-on noise, and hundreds
    // shred the frame into lines. Without them the contact is solid.
    let faulted = log([0.001, 1.0, 0.001], 0.1, 0.35, on_frac.unwrap_or(1.0));
    rows.number(keys[3], "", faulted);
    let switching = log([0.0, 1000.0, 0.01], 3.0, 12.0, switch_hz.unwrap_or(0.0));
    rows.number(keys[4], "Hz", switching);
}

fn memory(camera: &Camera, rows: &mut Rows<'_>) {
    let MemoryBend {
        faults,
        data_faults,
        temperature_c,
        reaches_jpeg,
    } = MemoryBend::default();
    // The panel's fresh fault, a10 stuck high, when the section holds none.
    let AddressFault {
        pin,
        kind,
        with,
        on_frac,
        switch_hz,
    } = faults.first().copied().unwrap_or(AddressFault {
        pin: 10,
        kind: FaultKind::High,
        with: None,
        on_frac: None,
        switch_hz: None,
    });
    let address: Vec<u8> = (0..camera.memory.column_bits.max(camera.memory.row_bits)).collect();
    let top = f64::from(address.len().saturating_sub(1) as u8);
    // The top row pins fold one band (a10, a9: a520-mirror-bank); a8 and lower add column
    // folds, a frame of tiles that shreds the scene, so the roller reaches down to a7 and
    // favours the row pins. The highest lies above a native still raw.
    let label = |pin: u8| pin.to_string();
    fault_list(
        rows,
        FaultList {
            keys: [
                "bend.memory.faults.pin",
                "bend.memory.faults.kind",
                "bend.memory.faults.with",
                "bend.memory.faults.on_frac",
                "bend.memory.faults.switch_hz",
            ],
            items: ordinal(&address, label, [top - 1.0, top - 2.0], |pin| {
                f64::from(pin) >= top - 4.0
            }),
            count: [1, 1],
            fresh: (pin, kind, with, on_frac, switch_hz),
        },
    );
    let DataFault {
        pin,
        kind,
        with,
        on_frac,
        switch_hz,
    } = data_faults.first().copied().unwrap_or(DataFault {
        pin: 6,
        kind: FaultKind::High,
        with: None,
        on_frac: None,
        switch_hz: None,
    });
    let data: Vec<u8> = (0..camera.memory.data_pins).collect();
    let bits = camera.adc.dsp_bits;
    let top = f64::from(bits.saturating_sub(1));
    // d5 soft contours, d6 posterised and readable (a520-stuck-bit), d8 washes the frame
    // pale and d9, the sample's top bit, flat, so the roller stops at d7; d3 and lower
    // show nothing on a thumbnail. Pins above the sample carry no bit of it.
    fault_list(
        rows,
        FaultList {
            keys: [
                "bend.memory.data_faults.pin",
                "bend.memory.data_faults.kind",
                "bend.memory.data_faults.with",
                "bend.memory.data_faults.on_frac",
                "bend.memory.data_faults.switch_hz",
            ],
            items: ordinal(&data, label, [top - 3.0, top - 2.0], |pin| pin + 2 < bits),
            count: [1, 1],
            fresh: (pin, kind, with, on_frac, switch_hz),
        },
    );
    // From 105 °C the first lost bits, 116 °C a speckle a thumbnail shows, 120 °C a fifth
    // of the samples, 125 °C buried (a520-hot-board); the knob stops at 120 °C.
    let reference = temperature_c.unwrap_or(camera.memory.reference_temp_c);
    let heat = linear(-20.0, 150.0, 116.0, 122.0, reference);
    rows.number("bend.memory.temperature_c", "°C", heat);
    // The roller turns it on only for a compressed-buffer contact of its own: with solid
    // faults or a hot chip the scan breaks from its first bytes and the frame is grey.
    rows.switch("bend.memory.reaches_jpeg", reaches_jpeg, [0.0, 0.0]);
    // The probes slide between pins and rails, the contacts' pressure and the heat gun move.
    rows.hold(
        &["bend.memory.reaches_jpeg"],
        "where the compressed buffer sits in the memory map, not a setting",
    );
}

fn reset(rows: &mut Rows<'_>) {
    let ResetBend {
        drop_hz,
        hold_px,
        reset_frac,
    } = ResetBend::default();
    // 4 kHz of 250-period runs: long streaks that leave the frame readable (a520-reset-drag).
    // A thumbnail shows streaks from about 6 kHz of 100-period runs; 50 kHz of 400 streaks
    // every edge.
    let drops = log([0.0, 100_000.0, 0.1], 6000.0, 50_000.0, drop_hz);
    rows.number("bend.reset.drop_hz", "Hz", drops);
    rows.number(
        "bend.reset.hold_px",
        "px",
        log([1.0, 2000.0, 1.0], 100.0, 400.0, hold_px),
    );
    // A weak reset shows from 0.23 down, blackening the brightest highlights; 0.2
    // solarises half the sky, 0.13 most highlights.
    rows.number(
        "bend.reset.reset_frac",
        "",
        linear(0.0, 1.0, 0.23, 0.13, reset_frac),
    );
}

fn serial(rows: &mut Rows<'_>) {
    let SerialBend { bit_error } = SerialBend::default();
    // 0.003 flashes a frame now and then, 0.03 corrupts most frames (a520-serial-noise).
    // A still is one frame, so it shows the link only if that frame takes a flip that
    // lands: one seed in five at 0.01, about half at 0.03, most at 0.1, where a flip of
    // the output-disable bit blacks out one frame in eight.
    rows.number(
        "bend.serial.bit_error",
        "",
        log([1e-5, 1.0, 1e-5], 0.025, 0.06, bit_error),
    );
}

fn leak(rows: &mut Rows<'_>) {
    let LeakBend {
        edge,
        radiance,
        spread_frac,
        colour,
        nir,
    } = LeakBend::default();
    let edge = match edge {
        Edge::Left => "left",
        Edge::Right => "right",
        Edge::Top => "top",
        Edge::Bottom => "bottom",
    };
    let edges = [
        ("left", 1.0, 1.0),
        ("right", 1.0, 1.0),
        ("top", 1.0, 1.0),
        ("bottom", 1.0, 1.0),
    ];
    rows.choices("bend.leak.edge", settings(&edges, edge));
    // 0.3 a soft glow at the edge, 1.0 whites a quarter of the frame (a520-light-leak);
    // past 0.6, or spread past half the frame, the glow whites out most of a thumbnail.
    let glow = log([0.01, 10.0, 0.01], 0.15, 0.55, radiance);
    rows.number("bend.leak.radiance", "× white", glow);
    let spread = log([0.01, 2.0, 0.01], 0.12, 0.45, spread_frac);
    rows.number("bend.leak.spread_frac", "", spread);
    let channels = [
        "bend.leak.colour[0]",
        "bend.leak.colour[1]",
        "bend.leak.colour[2]",
    ];
    for (key, value) in channels.into_iter().zip(colour) {
        rows.number(key, "× white", fixed(0.0, 2.0, Scale::Linear, value));
    }
    rows.number(
        "bend.leak.nir",
        "× daylight",
        linear(0.0, 5.0, 1.0, 1.5, nir),
    );
    // A hand shading the gap changes how much light comes in and how far it spreads.
    rows.hold(&["bend.leak.edge"], "where the body is open");
    rows.hold(
        &[
            "bend.leak.colour[0]",
            "bend.leak.colour[1]",
            "bend.leak.colour[2]",
            "bend.leak.nir",
        ],
        "the leaking light's spectrum, set by what it passes through",
    );
}

/// The file's spelling of a mosaic phase.
fn phase_label(phase: [u8; 2]) -> String {
    format!("[{}, {}]", phase[0], phase[1])
}

#[expect(
    clippy::unneeded_field_pattern,
    reason = "every field is named so that a new one fails to compile; the colour matrix has no range"
)]
fn processor(camera: &Camera, rows: &mut Rows<'_>) {
    let IspOverride {
        wb,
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
        ae_mode,
        ae_tau_s,
        cfa_phase,
    } = IspOverride::default();
    let isp = &camera.isp;
    let wb = match wb.unwrap_or_default() {
        WbMode::Daylight => "daylight",
        WbMode::Auto => "auto",
        WbMode::Servo => "servo",
    };
    let modes = [
        ("daylight", 0.3, 0.3),
        ("auto", 0.5, 0.4),
        ("servo", 0.2, 0.3),
    ];
    rows.choices("isp.wb", settings(&modes, wb));
    let tau = Scale::Log { smallest: 0.01 };
    let wb_tau = wb_tau_s.unwrap_or(isp.wb_tau_s);
    rows.number("isp.wb_tau_s", "s", fixed(0.01, 10.0, tau, wb_tau));
    // The destroyed end lies a stop and a half from the camera's gain; the roller turns
    // either way of the camera's value.
    let gain = [0.25, 8.0, 0.25];
    let stops = math::exp2(1.5);
    let r = wb_r_gain.unwrap_or(isp.wb_r_gain);
    let b = wb_b_gain.unwrap_or(isp.wb_b_gain);
    rows.number("isp.wb_r_gain", "×", log(gain, r, r * stops, r));
    rows.number("isp.wb_b_gain", "×", log(gain, b, b * stops, b));
    let contrast = tone_contrast.unwrap_or(isp.tone_contrast);
    let slope = log([0.25, 4.0, 0.25], contrast, contrast * 2.25, contrast);
    rows.number("isp.tone_contrast", "×", slope);
    let toe = tone_toe.unwrap_or(isp.tone_toe);
    rows.number("isp.tone_toe", "", linear(0.0, 0.2, toe, 0.15, toe));
    let shoulder = tone_shoulder.unwrap_or(isp.tone_shoulder);
    rows.number(
        "isp.tone_shoulder",
        "",
        linear(0.0, 1.0, shoulder, 0.6, shoulder),
    );
    radii(
        camera,
        rows,
        [chroma_nr_frac, luma_nr_frac, sharpen_radius_frac],
    );
    let sharpen = sharpen_gain.unwrap_or(isp.sharpen_gain);
    rows.number(
        "isp.sharpen_gain",
        "×",
        linear(0.0, 4.0, sharpen, 3.0, sharpen),
    );
    let target = ae_target.unwrap_or(isp.ae_target);
    rows.number("isp.ae_target", "", fixed(0.01, 1.0, Scale::Linear, target));
    let ae = match ae_mode.unwrap_or(isp.ae_mode) {
        AeMode::Fixed => "fixed",
        AeMode::Scene => "scene",
        AeMode::Servo => "servo",
    };
    let modes = [
        ("fixed", 0.3, 0.4),
        ("scene", 0.5, 0.3),
        ("servo", 0.2, 0.3),
    ];
    rows.choices("isp.ae_mode", settings(&modes, ae));
    let ae_tau = ae_tau_s.unwrap_or(isp.ae_tau_s);
    rows.number("isp.ae_tau_s", "s", fixed(0.01, 10.0, tau, ae_tau));
    // [1, 1] swaps red and blue and stays a photograph; [1, 0] and [0, 1] develop a maze
    // under a magenta or green cast, which so many other bends' colour-phase faults share
    // that it stays the rarer setting.
    let phases = [
        ("[0, 0]", 0.0, 0.0),
        ("[1, 1]", 1.0, 0.6),
        ("[1, 0]", 0.0, 0.2),
        ("[0, 1]", 0.0, 0.2),
    ];
    let phase = phase_label(cfa_phase.unwrap_or([0, 0]));
    rows.choices("isp.cfa_phase", settings(&phases, &phase));
    let jpeg = match camera.still.jpeg {
        Quality::Superfine => "superfine",
        Quality::Fine => "fine",
        Quality::Normal => "normal",
    };
    let qualities = [
        ("superfine", 0.0, 0.0),
        ("fine", 0.6, 0.2),
        ("normal", 0.4, 0.8),
    ];
    rows.choices("readout.jpeg", settings(&qualities, jpeg));
    rows.hold_all(FIRMWARE);
}

/// The noise reduction and sharpening radii, which the roller leaves alone.
///
/// Their knobs are in pixels of the frame; the table gives them in pixels of the native
/// width: 20 for the chroma noise reduction, 10 for the others.
fn radii(camera: &Camera, rows: &mut Rows<'_>, presets: [Option<f64>; 3]) {
    let isp = &camera.isp;
    let pixel = 1.0 / f64::from(camera.sensor.native_width.max(1));
    let fields = [
        ("isp.chroma_nr_frac", 20.0, isp.chroma_nr_frac),
        ("isp.luma_nr_frac", 10.0, isp.luma_nr_frac),
        ("isp.sharpen_radius_frac", 10.0, isp.sharpen_radius_frac),
    ];
    for ((key, pixels, camera_value), preset) in fields.into_iter().zip(presets) {
        let default = preset.unwrap_or(camera_value);
        rows.number(key, "", fixed(0.0, pixels * pixel, Scale::Linear, default));
    }
}

/// The ranges of the `[drift]` section.
///
/// A twentieth of a knob's working span is about where the hands start to show on the
/// sample's pan; half of it sweeps a bend from barely there to nearly buried, and the
/// wrecked end's two thirds is a bender who cannot leave the knobs alone. The knob's
/// speeds run from a hand resting for minutes to a tremor; a roll's from a new heading
/// every five seconds to one every two thirds of a second, which a stepping bend (the
/// reclock, the rail) crosses a few times a second at most, so no band strobes. Jogs
/// run from one in a long take to several a second.
pub(crate) fn drift() -> DriftRanges {
    let Drift {
        wander_frac,
        speed_hz,
        jog_hz,
    } = Drift::default();
    let max = Drift::MAX_RATE_HZ;
    DriftRanges {
        wander_frac: linear(0.0, 1.0, 0.05, 0.65, wander_frac),
        speed_hz: log([0.01, max, 0.01], 0.2, 1.5, speed_hz),
        jog_hz: log([0.0, max, 0.001], 0.02, 1.0, jog_hz),
    }
}
