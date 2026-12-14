//! The section rollers: each rebuilds one section of a preset from its ranges.
//!
//! A section takes one or more parts, the aspects of its bend a bender works on (the
//! rail's sag, ripple and spikes; the SDRAM's address pins, data pins, heat and
//! compressed buffer). An archetype names the parts its story needs; the roller adds
//! more as the severity grows, up to the section's count in [`tuning::parts`].

use std::str::FromStr;

use crate::afe::{GainMod, Inject, Wave};
use crate::bus::{Function, PotNode, Target};
use crate::codec::Quality;
use crate::isp::{AeMode, WbMode};
use crate::math;
use crate::preset::{
    AddressFault, AfeBend, BusBend, ClockBend, DataFault, Edge, FaultKind, IspOverride, LeakBend,
    MemoryBend, OpticsBend, RailBend, ReclockBend, ResetBend, SensorBend, SensorOverride,
    SerialBend,
};
use crate::random::draw::{Draw, lerp, round, round_places};
use crate::random::range::{Choices, Number};
use crate::random::tuning::{self, Register};
use crate::random::{Ranges, Section};
use crate::{Camera, Preset};

/// An aspect of a section's bend that a roll works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    /// The bus bend's circuit: pins, function, components.
    Bridge,
    /// The CCD's charge transfer efficiency.
    TransferLoss,
    /// Stalls and double pulses on the vertical clocks.
    VerticalFaults,
    /// Glitch bands on the horizontal register's clocks.
    RegisterGlitches,
    /// An oscillator injected at the AFE input.
    Injection,
    /// An oscillator on the programmable gain.
    GainModulation,
    /// The CDS reset sample taken late.
    CdsLag,
    /// The IR-cut filter pulled off the sensor.
    Infrared,
    /// The lens reassembled with lateral colour and a decentred element.
    Lens,
    /// The sensor heated.
    Heat,
    /// The substrate bias moved, with a long exposure when lowered.
    Bias,
    /// Column and cluster defects.
    Defects,
    /// A steady load on a weak source.
    Sag,
    /// Ripple on the source.
    Ripple,
    /// Load spikes on a weak source.
    Spikes,
    /// The replacement oscillator.
    Reclock,
    /// Faulted SDRAM address pins.
    AddressPins,
    /// Faulted SDRAM data pins.
    DataPins,
    /// The SDRAM heated.
    MemoryHeat,
    /// A marginal contact under the compressed buffer.
    Compressed,
    /// Missed reset-gate pulses.
    Drops,
    /// Weak reset-gate pulses.
    WeakReset,
    /// Bit errors on the serial link.
    BitErrors,
    /// A light leak's glow.
    Glow,
    /// The processor's white balance.
    WhiteBalance,
    /// The processor's exposure mode.
    Exposure,
    /// The processor's tone curve.
    Tone,
    /// The processor's mosaic phase.
    Mosaic,
    /// The JPEG quality the camera writes.
    Jpeg,
    /// The processor's sharpening.
    Sharpen,
}

/// Rebuilds `section` of `preset` with the parts `required` and more as the severity allows.
///
/// The processor's colour matrix, which the table does not cover and no roll sets,
/// stays as the preset writes it.
pub(crate) fn roll(
    section: Section,
    ranges: &Ranges,
    camera: &Camera,
    draw: &mut Draw,
    required: &[Part],
    preset: &mut Preset,
) {
    let matrix = colour_matrix(preset);
    section.clear(preset);
    let parts = choose(section, draw, required);
    let has = |part: Part| parts.contains(&part);
    let bend = &mut preset.bend;
    match section {
        Section::Bus => bend.bus = bus(ranges, draw),
        Section::Clocks => bend.clocks = Some(clocks(ranges, draw, &has)),
        Section::Afe => bend.afe = Some(afe(ranges, camera, draw, &has)),
        Section::Optics => bend.optics = Some(optics(ranges, draw, &has)),
        Section::Sensor => {
            let (exposure, sensor) = sensor(ranges, draw, &has);
            preset.sensor = exposure;
            preset.bend.sensor = Some(sensor);
        }
        Section::Rail => bend.rail = Some(rail(ranges, camera, draw, &has)),
        Section::Clock => {
            let feed = bend.rail;
            bend.clock = Some(clock(ranges, camera, draw, feed.as_ref()));
        }
        Section::Memory => bend.memory = Some(memory(ranges, camera, draw, &has)),
        Section::Reset => bend.reset = Some(reset(ranges, draw, &has)),
        Section::Serial => {
            bend.serial = Some(SerialBend {
                bit_error: value(draw, ranges.number("bend.serial.bit_error"), 2),
            });
        }
        Section::Leak => bend.leak = Some(leak(ranges, draw)),
        Section::Processor => {
            let (isp, jpeg) = processor(ranges, draw, &has);
            preset.isp = isp;
            preset.readout.jpeg = jpeg;
            keep_colour_matrix(preset, matrix);
        }
    }
}

/// The processor's colour matrix `preset` writes, which no roll sets.
pub(crate) fn colour_matrix(preset: &Preset) -> Option<[[f64; 3]; 3]> {
    preset.isp.as_ref().and_then(|isp| isp.xyz_to_cam)
}

/// Writes `matrix`, if any, back into the processor's settings of a rolled `preset`.
pub(crate) fn keep_colour_matrix(preset: &mut Preset, matrix: Option<[[f64; 3]; 3]>) {
    if matrix.is_some() {
        preset.isp.get_or_insert_default().xyz_to_cam = matrix;
    }
}

/// The parts a section takes: `required`, then weighted extras up to its count at the severity.
///
/// A part that takes its section alone ([`tuning::ALONE`]) is never an extra, and a
/// section that requires one takes no extras.
fn choose(section: Section, draw: &mut Draw, required: &[Part]) -> Vec<Part> {
    let table = tuning::parts(section);
    let count = draw.count(table.count).max(required.len()).max(1);
    let mut parts: Vec<Part> = required.to_vec();
    if parts.iter().any(|part| tuning::ALONE.contains(part)) {
        return parts;
    }
    for &(always_in, part) in &tuning::ALWAYS {
        if always_in == section && !parts.contains(&part) {
            parts.push(part);
        }
    }
    let mut weights: Vec<f64> = table
        .parts
        .iter()
        .map(|&(part, clean, destroyed)| {
            let taken = parts.contains(&part);
            let alone = tuning::ALONE.contains(&part) && !parts.is_empty();
            if taken || alone {
                0.0
            } else {
                lerp([clean, destroyed], draw.severity())
            }
        })
        .collect();
    while parts.len() < count {
        let Some(index) = draw.weighted_index(&weights) else {
            break;
        };
        let part = table.parts[index].0;
        parts.push(part);
        if tuning::ALONE.contains(&part) {
            break;
        }
        weights[index] = 0.0;
        for (weight, &(other, _, _)) in weights.iter_mut().zip(table.parts) {
            if tuning::ALONE.contains(&other) {
                *weight = 0.0;
            }
        }
    }
    parts
}

/// A value of `number` at the severity, rounded to `digits` significant digits, within bounds.
fn value(draw: &mut Draw, number: &Number, digits: usize) -> f64 {
    round(draw.number(number), digits).clamp(number.min, number.max)
}

/// A value of `number` anywhere between its ends, rounded, within bounds.
fn free(draw: &mut Draw, number: &Number, digits: usize) -> f64 {
    round(draw.free(number), digits).clamp(number.min, number.max)
}

/// The label of one weighted setting of `choices`, if any has weight.
fn pick<'a>(draw: &mut Draw, choices: &'a Choices) -> Option<&'a str> {
    draw.pick(choices)
        .map(|index| choices.items[index].label.as_str())
}

/// The label of one weighted setting of `choices` other than its default, if any has weight.
///
/// For a processor setting the default is the camera's own, which would change nothing.
fn pick_other<'a>(draw: &mut Draw, choices: &'a Choices) -> Option<&'a str> {
    let mut others = choices.clone();
    if let Some(item) = choices
        .default
        .and_then(|index| others.items.get_mut(index))
    {
        item.clean = 0.0;
        item.destroyed = 0.0;
    }
    draw.pick(&others)
        .map(|index| choices.items[index].label.as_str())
}

/// Parses a label the table wrote from a value of the same type.
///
/// # Panics
///
/// Panics if the label does not parse: the table and the parser disagree, a bug.
fn parse<T: FromStr>(label: &str) -> T {
    label
        .parse()
        .unwrap_or_else(|_| panic!("the range table's label {label:?} does not parse"))
}

/// Parses a pin number the table wrote.
fn pin(label: &str) -> u8 {
    parse(label)
}

fn bus(ranges: &Ranges, draw: &mut Draw) -> Option<BusBend> {
    let function = match pick(draw, ranges.choices("bend.bus.function")) {
        Some("invert") => Function::Invert,
        Some("divide") => Function::Divide,
        _ => Function::Bypass,
    };
    // A gate's output on one of the top bits rewrites the frame into noise or a flat
    // field: the inverter and the divider reach only the pins below them.
    let mut targets = ranges.choices("bend.bus.target").clone();
    if function != Function::Bypass {
        let highest = targets
            .items
            .iter()
            .filter_map(|item| item.label.parse::<Target>().ok())
            .filter_map(|target| match target {
                Target::Pin(pin) => Some(pin),
                Target::Gnd => None,
            })
            .max()
            .unwrap_or(0);
        let ceiling = highest.saturating_sub(tuning::GATE_TOP_PINS);
        for item in &mut targets.items {
            if matches!(item.label.parse::<Target>(), Ok(Target::Pin(pin)) if pin > ceiling) {
                item.clean = 0.0;
                item.destroyed = 0.0;
            }
        }
    }
    let target: Target = parse(pick(draw, &targets)?);
    // A pin bridged into itself changes nothing: the sources are the other pins.
    let mut sources = ranges.choices("bend.bus.source_pins").clone();
    for item in &mut sources.items {
        if Target::Pin(pin(&item.label)) == target {
            item.clean = 0.0;
            item.destroyed = 0.0;
        }
    }
    let mut source_pins: Vec<u8> = draw
        .pick_many(&sources)
        .into_iter()
        .map(|index| pin(&sources.items[index].label))
        .collect();
    if source_pins.is_empty() {
        return None;
    }
    source_pins.sort_unstable_by(|a, b| b.cmp(a));
    // The capacitor sets how far along a line its charge looks, not the damage.
    let cap_uf = free(draw, ranges.number("bend.bus.cap_uf"), 2);
    let pot_kohm = value(draw, ranges.number("bend.bus.pot_kohm"), 2);
    let pot_node = match pick(draw, ranges.choices("bend.bus.pot_node")) {
        Some("s") => PotNode::S,
        _ => PotNode::F,
    };
    let series_ohm = if draw.chance_at(tuning::BUS_SERIES_CHANCE) {
        value(draw, ranges.number("bend.bus.series_ohm"), 2)
    } else {
        0.0
    };
    // Joined to its own inputs on a common bus, a gate latches the frame flat.
    let common_bus =
        draw.switch(ranges.switch("bend.bus.common_bus")) && function == Function::Bypass;
    Some(BusBend {
        source_pins,
        target,
        function,
        cap_uf,
        pot_kohm,
        pot_node,
        series_ohm,
        common_bus,
    })
}

fn clocks(ranges: &Ranges, draw: &mut Draw, has: &impl Fn(Part) -> bool) -> ClockBend {
    let mut bend = ClockBend::default();
    if has(Part::TransferLoss) {
        let cte = ranges.number("bend.clocks.cte");
        let loss = round(1.0 - draw.number(cte), 2);
        bend.cte = Some(round_places(1.0 - loss, 9).clamp(cte.min, cte.max));
    }
    if has(Part::VerticalFaults) {
        bend.v_pulse_drop_hz = value(draw, ranges.number("bend.clocks.v_pulse_drop_hz"), 2);
        bend.v_stall_lines = value(draw, ranges.number("bend.clocks.v_stall_lines"), 2);
    }
    if has(Part::RegisterGlitches) {
        bend.h_glitch_hz = value(draw, ranges.number("bend.clocks.h_glitch_hz"), 2);
        bend.h_shift_frac = value(draw, ranges.number("bend.clocks.h_shift_frac"), 2);
    }
    bend
}

/// An oscillator's waveform, frequency and tilt.
struct Oscillator {
    wave: Wave,
    freq_hz: f64,
    phase_skew: f64,
}

/// Draws an oscillator from the ranges under `prefix` (`bend.afe.inject`, `bend.afe.gain_mod`).
fn oscillator(ranges: &Ranges, camera: &Camera, draw: &mut Draw, prefix: &str) -> Oscillator {
    let wave = match pick(draw, ranges.choices(&format!("{prefix}.wave"))) {
        Some("sine") => Wave::Sine,
        Some("saw") => Wave::Saw,
        Some("noise") => Wave::Noise,
        _ => Wave::Square,
    };
    let frequency = ranges.number(&format!("{prefix}.freq_hz"));
    let freq_hz = match draw.weighted(&tuning::FREQUENCY_REGISTERS) {
        Register::Mains => {
            if draw.chance(0.5) {
                50.0
            } else {
                60.0
            }
        }
        Register::Low => round(draw.log_uniform(tuning::LOW_HZ), 2),
        Register::High => round(draw.log_uniform(tuning::HIGH_HZ), 2),
        Register::Carrier => {
            let offset = draw.uniform([-tuning::CARRIER_OFFSET, tuning::CARRIER_OFFSET]);
            round_places(camera.still.pixel_clock_hz * (0.5 + offset), 2)
        }
    }
    .clamp(frequency.min, frequency.max);
    let skew = ranges.number(&format!("{prefix}.phase_skew"));
    let phase_skew = if draw.chance_at(tuning::SKEW_CHANCE) {
        let magnitude = round(draw.number(skew), 2);
        (draw.sign() * magnitude).clamp(skew.min, skew.max)
    } else {
        0.0
    };
    Oscillator {
        wave,
        freq_hz,
        phase_skew,
    }
}

fn afe(ranges: &Ranges, camera: &Camera, draw: &mut Draw, has: &impl Fn(Part) -> bool) -> AfeBend {
    let mut bend = AfeBend::default();
    if has(Part::Injection) {
        let Oscillator {
            wave,
            freq_hz,
            phase_skew,
        } = oscillator(ranges, camera, draw, "bend.afe.inject");
        bend.inject = Some(Inject {
            wave,
            freq_hz,
            amplitude_v: value(draw, ranges.number("bend.afe.inject.amplitude_v"), 2),
            phase_skew,
        });
    }
    if has(Part::GainModulation) {
        let own = oscillator(ranges, camera, draw, "bend.afe.gain_mod");
        let shared = draw.chance(tuning::SHARED_CARRIER);
        let (wave, freq_hz, phase_skew) = match &bend.inject {
            Some(inject) if shared => (inject.wave, inject.freq_hz, inject.phase_skew),
            _ => (own.wave, own.freq_hz, own.phase_skew),
        };
        bend.gain_mod = Some(GainMod {
            wave,
            freq_hz,
            depth: value(draw, ranges.number("bend.afe.gain_mod.depth"), 2),
            phase_skew,
        });
    }
    if has(Part::CdsLag) {
        let lag = ranges.number("bend.afe.cds_lag_px");
        let mut periods = draw.number(lag).round().max(1.0);
        let odd = (periods as u32) % 2 == 1;
        if odd && draw.chance(tuning::EVEN_LAG) {
            periods += 1.0;
        }
        bend.cds_lag_px = periods.clamp(lag.min, lag.max);
        bend.cds_mix = value(draw, ranges.number("bend.afe.cds_mix"), 2);
    }
    bend
}

fn optics(ranges: &Ranges, draw: &mut Draw, has: &impl Fn(Part) -> bool) -> OpticsBend {
    // The section's default pulls the filter; a roll that leaves it alone says so.
    let mut bend = OpticsBend {
        ir_cut_pulled_frac: 0.0,
        ..OpticsBend::default()
    };
    if has(Part::Infrared) {
        bend.ir_cut_pulled_frac = value(draw, ranges.number("bend.optics.ir_cut_pulled_frac"), 2);
        if draw.chance(tuning::FOLIAGE_CHANCE) {
            bend.foliage_nir = free(draw, ranges.number("bend.optics.foliage_nir"), 2);
        }
        bend.nir_scale = free(draw, ranges.number("bend.optics.nir_scale"), 2);
    }
    if has(Part::Lens) {
        let red = value(draw, ranges.number("bend.optics.lateral_ca_frac[0]"), 2);
        let blue_range = ranges.number("bend.optics.lateral_ca_frac[1]");
        let blue =
            round(red * draw.uniform(tuning::BLUE_CA_RATIO), 2) * blue_range.destroyed.signum();
        let sign = draw.sign();
        bend.lateral_ca_frac = Some([
            (sign * red).clamp(-0.05, 0.05),
            (sign * blue).clamp(blue_range.min, blue_range.max),
        ]);
        let offset = ranges.number("bend.optics.decentre_frac[0]");
        let magnitude = draw.number(offset);
        let (sin, cos) = math::sin_cos(draw.uniform([0.0, std::f64::consts::TAU]));
        bend.decentre_frac = [
            round(magnitude * cos, 2).clamp(offset.min, offset.max),
            round(magnitude * sin, 2).clamp(offset.min, offset.max),
        ];
    }
    bend
}

fn sensor(
    ranges: &Ranges,
    draw: &mut Draw,
    has: &impl Fn(Part) -> bool,
) -> (Option<SensorOverride>, SensorBend) {
    let mut bend = SensorBend::default();
    let mut exposure = None;
    if has(Part::Heat) {
        let temperature = ranges.number("bend.sensor.temperature_c");
        bend.temperature_c = Some(
            draw.number(temperature)
                .round()
                .clamp(temperature.min, temperature.max),
        );
    }
    if has(Part::Bias) {
        let bias = ranges.number("bend.sensor.substrate_v");
        let nominal = bias.default;
        if draw.chance_at(tuning::BLOOM_CHANCE) {
            // Lowered, the drain spills only what is clipped already: overexpose.
            let t = draw.position();
            let lowered = nominal - lerp(tuning::BLOOM_BIAS_V, t);
            bend.substrate_v = Some(round_places(lowered, 1).clamp(bias.min, bias.max));
            let time = ranges.number("sensor.exposure_s");
            exposure = Some(SensorOverride {
                exposure_s: Some(value(draw, time, 2)),
            });
        } else {
            bend.substrate_v = Some(round_places(draw.number(bias), 1).clamp(bias.min, bias.max));
        }
    }
    if has(Part::Defects) {
        let mut kinds = [
            "bend.sensor.dead_columns_per_mpix",
            "bend.sensor.hot_columns_per_mpix",
            "bend.sensor.trap_columns_per_mpix",
            "bend.sensor.dead_clusters_per_mpix",
            "bend.sensor.hot_clusters_per_mpix",
        ];
        draw.shuffle(&mut kinds);
        let count = draw.count(tuning::DEFECT_KINDS);
        for key in kinds.into_iter().take(count) {
            let density = value(draw, ranges.number(key), 2);
            match key {
                "bend.sensor.dead_columns_per_mpix" => bend.dead_columns_per_mpix = density,
                "bend.sensor.hot_columns_per_mpix" => bend.hot_columns_per_mpix = density,
                "bend.sensor.trap_columns_per_mpix" => {
                    bend.trap_columns_per_mpix = density;
                    bend.trap_capacity_e =
                        Some(value(draw, ranges.number("bend.sensor.trap_capacity_e"), 2));
                }
                "bend.sensor.dead_clusters_per_mpix" => bend.dead_clusters_per_mpix = density,
                _ => bend.hot_clusters_per_mpix = density,
            }
        }
    }
    (exposure, bend)
}

fn rail(
    ranges: &Ranges,
    camera: &Camera,
    draw: &mut Draw,
    has: &impl Fn(Part) -> bool,
) -> RailBend {
    let mut bend = RailBend::default();
    let source = ranges.number("bend.rail.source_ohm");
    if has(Part::Sag) {
        bend.load_ma = value(draw, ranges.number("bend.rail.load_ma"), 2);
        bend.source_ohm = Some(value(draw, source, 2));
    }
    if has(Part::Ripple) {
        bend.ripple_mv = value(draw, ranges.number("bend.rail.ripple_mv"), 2);
        bend.ripple_hz = free(draw, ranges.number("bend.rail.ripple_hz"), 2);
    }
    if has(Part::Spikes) {
        bend.spike_ma = value(draw, ranges.number("bend.rail.spike_ma"), 2);
        bend.spike_hz = value(draw, ranges.number("bend.rail.spike_hz"), 2);
        bend.spike_ms = free(draw, ranges.number("bend.rail.spike_ms"), 2);
        // Spikes reach the lockout only through a weak source.
        if bend.source_ohm.is_none() {
            bend.source_ohm = Some(value(draw, source, 2));
        }
        keep_above_brownout(camera, &mut bend);
    }
    bend
}

/// Lowers the spikes of `bend` so that one on the ripple's trough leaves the processor running.
///
/// Below the processor's brownout the frame is dead from the spike on, which no band
/// should reach: a spike may take the rail down to [`tuning::BROWNOUT_MARGIN_V`] above
/// it, and spikes with too little room to show are left out.
fn keep_above_brownout(camera: &Camera, bend: &mut RailBend) {
    let power = &camera.power;
    let source = bend.source_ohm.unwrap_or(power.source_ohm);
    let trough = power.rail_v - (bend.load_ma * source + bend.ripple_mv) * 1e-3;
    let room_v = trough - power.dsp_brownout_v - tuning::BROWNOUT_MARGIN_V;
    let most_ma = room_v / source * 1e3;
    if bend.spike_ma <= most_ma {
        return;
    }
    // Two significant digits, rounded down, so the rounding cannot take it past the room.
    let lowered = round(most_ma * 0.95, 2);
    if lowered < tuning::SMALLEST_SPIKE_MA {
        bend.spike_ma = 0.0;
        bend.spike_hz = 0.0;
    } else {
        bend.spike_ma = lowered;
    }
}

/// Pixel periods of one still readout line of `camera`: optical black, image and blanking.
fn line_periods(camera: &Camera) -> f64 {
    f64::from(camera.sensor.ob_cols + camera.sensor.native_width + camera.still.hblank_px)
}

fn clock(
    ranges: &Ranges,
    camera: &Camera,
    draw: &mut Draw,
    rail: Option<&RailBend>,
) -> ReclockBend {
    let osc = ranges.number("bend.clock.osc_mhz");
    let nominal = osc.default;
    // The detune follows the severity in parts per million on a logarithmic scale.
    let detune = Number {
        min: 0.0,
        max: f64::MAX,
        scale: crate::random::Scale::Log { smallest: 1e-3 },
        clean: (osc.clean / nominal - 1.0).abs() * 1e6,
        destroyed: (osc.destroyed / nominal - 1.0).abs() * 1e6,
        default: 0.0,
    };
    let mut ppm = draw.number(&detune) * draw.sign();
    let free_run = draw.chance_at(tuning::FREE_RUN_CHANCE);
    let free_drift = value(draw, ranges.number("bend.clock.drift_ppm"), 2);
    let drift_hz = value(draw, ranges.number("bend.clock.drift_hz"), 2);
    let window = value(draw, ranges.number("bend.clock.hd_lock_px"), 2);
    let slip = math::exp(lerp(
        [
            math::ln(tuning::LOCK_SLIP[0]),
            math::ln(tuning::LOCK_SLIP[1]),
        ],
        draw.position(),
    ));
    let supply = ReclockBend::new(nominal).ppm_per_v;
    let line = line_periods(camera) * 1e-6;
    let (drift_ppm, hd_lock_px) = match rail {
        // The oscillator follows a bent rail: its ripple is part of the wander, which a
        // free-running line counter would add up into a sheared frame, so the processor
        // holds the lines, with a window no narrower than the ripple's slip allows at the
        // severity, and the drift takes what the ripple leaves. The bender trimmed the
        // oscillator to the sagging rail's mean, so the sag does not detune it.
        Some(rail) => {
            let source = rail.source_ohm.unwrap_or(camera.power.source_ohm);
            ppm += supply * rail.load_ma * source * 1e-3;
            // A spike on a crest or a trough adds its dip to the ripple's swing.
            let ripple = supply * (rail.ripple_mv + rail.spike_ma * source) * 1e-3;
            let window = round(window.max(ripple * line / slip), 2);
            let wander = slip * window / line;
            (round((wander - ripple).max(0.0), 2), window)
        }
        None if free_run => (free_drift, 0.0),
        None => (round(slip * window / line, 2), window),
    };
    let mut bend =
        ReclockBend::new(round_places(nominal * (1.0 + ppm * 1e-6), 6).clamp(osc.min, osc.max));
    let drift_range = ranges.number("bend.clock.drift_ppm");
    bend.drift_ppm = drift_ppm.clamp(drift_range.min, drift_range.max);
    bend.drift_hz = drift_hz;
    bend.hd_lock_px = hd_lock_px;
    bend
}

/// The fields one fault of either list takes.
struct Fault {
    pin: u8,
    kind: FaultKind,
    with: Option<u8>,
    on_frac: Option<f64>,
    switch_hz: Option<f64>,
}

/// Draws faults on the pins of the list `list` (`bend.memory.faults`, `bend.memory.data_faults`).
fn faults(ranges: &Ranges, draw: &mut Draw, list: &str) -> Vec<Fault> {
    let pins = ranges.choices(&format!("{list}.pin"));
    let kinds = ranges.choices(&format!("{list}.kind"));
    let partners = ranges.choices(&format!("{list}.with"));
    let on_frac = ranges.number(&format!("{list}.on_frac"));
    let switch_hz = ranges.number(&format!("{list}.switch_hz"));
    let chosen: Vec<u8> = draw
        .pick_many(pins)
        .into_iter()
        .map(|index| pin(&pins.items[index].label))
        .collect();
    let mut used = chosen.clone();
    let mut faults = Vec::with_capacity(chosen.len());
    for pin_number in chosen {
        let mut kind = match pick(draw, kinds) {
            Some("low") => FaultKind::Low,
            Some("bridge") => FaultKind::Bridge,
            _ => FaultKind::High,
        };
        let mut with = None;
        if kind == FaultKind::Bridge {
            // The partner is a pin of the list that carries no fault yet.
            let mut free_partners = partners.clone();
            for item in &mut free_partners.items {
                if used.contains(&pin(&item.label)) {
                    item.clean = 0.0;
                    item.destroyed = 0.0;
                }
            }
            match draw.pick(&free_partners) {
                Some(index) => {
                    let partner = pin(&free_partners.items[index].label);
                    used.push(partner);
                    with = Some(partner);
                }
                None => kind = FaultKind::High,
            }
        }
        let marginal = draw.chance_at(tuning::MARGINAL_CHANCE);
        faults.push(Fault {
            pin: pin_number,
            kind,
            with,
            on_frac: marginal.then(|| value(draw, on_frac, 2)),
            switch_hz: marginal.then(|| value(draw, switch_hz, 2)),
        });
    }
    faults
}

fn memory(
    ranges: &Ranges,
    camera: &Camera,
    draw: &mut Draw,
    has: &impl Fn(Part) -> bool,
) -> MemoryBend {
    let mut bend = MemoryBend::default();
    if has(Part::AddressPins) {
        bend.faults = faults(ranges, draw, "bend.memory.faults")
            .into_iter()
            .map(|fault| AddressFault {
                pin: fault.pin,
                kind: fault.kind,
                with: fault.with,
                on_frac: fault.on_frac,
                switch_hz: fault.switch_hz,
            })
            .collect();
    }
    if has(Part::DataPins) {
        bend.data_faults = faults(ranges, draw, "bend.memory.data_faults")
            .into_iter()
            .map(|fault| DataFault {
                pin: fault.pin,
                kind: fault.kind,
                with: fault.with,
                on_frac: fault.on_frac,
                switch_hz: fault.switch_hz,
            })
            .collect();
    }
    if has(Part::MemoryHeat) {
        let temperature = ranges.number("bend.memory.temperature_c");
        bend.temperature_c = Some(
            draw.number(temperature)
                .round()
                .clamp(temperature.min, temperature.max),
        );
    }
    if has(Part::Compressed) {
        bend.reaches_jpeg = true;
        compressed(camera, draw, &mut bend);
    }
    bend
}

/// Adds a marginal contact that reaches only the compressed buffer, if a pin is free.
///
/// A data pin above the processor's sample carries no bit of the raw, so its contact
/// rots the scan alone (a520-card-rot); without one, the highest address pin, whose
/// row bit lies above a native still raw (a520-strip-repeat).
fn compressed(camera: &Camera, draw: &mut Draw, bend: &mut MemoryBend) {
    let t = draw.position();
    let on_frac = Some(round(lerp(tuning::COMPRESSED_ON_FRAC, t), 2));
    let switch_hz = Some(round(draw.uniform(tuning::COMPRESSED_SWITCH_HZ), 2));
    let named = |pin: u8, faults: &[(u8, Option<u8>)]| {
        faults
            .iter()
            .any(|&(faulted, with)| faulted == pin || with == Some(pin))
    };
    let data: Vec<(u8, Option<u8>)> = bend.data_faults.iter().map(|f| (f.pin, f.with)).collect();
    let spare: Vec<u8> = (camera.adc.dsp_bits..camera.memory.data_pins)
        .filter(|&pin| !named(pin, &data))
        .collect();
    if !spare.is_empty() {
        let index = ((draw.unit() * spare.len() as f64) as usize).min(spare.len() - 1);
        bend.data_faults.push(DataFault {
            pin: spare[index],
            kind: FaultKind::Low,
            with: None,
            on_frac,
            switch_hz,
        });
        return;
    }
    let address: Vec<(u8, Option<u8>)> = bend.faults.iter().map(|f| (f.pin, f.with)).collect();
    let top = camera
        .memory
        .column_bits
        .max(camera.memory.row_bits)
        .saturating_sub(1);
    if !named(top, &address) {
        bend.faults.push(AddressFault {
            pin: top,
            kind: FaultKind::Low,
            with: None,
            on_frac,
            switch_hz,
        });
    }
}

fn reset(ranges: &Ranges, draw: &mut Draw, has: &impl Fn(Part) -> bool) -> ResetBend {
    let mut bend = ResetBend::default();
    if has(Part::Drops) {
        bend.drop_hz = value(draw, ranges.number("bend.reset.drop_hz"), 2);
        bend.hold_px = value(draw, ranges.number("bend.reset.hold_px"), 2);
    }
    if has(Part::WeakReset) {
        bend.reset_frac = value(draw, ranges.number("bend.reset.reset_frac"), 2);
    }
    bend
}

fn leak(ranges: &Ranges, draw: &mut Draw) -> LeakBend {
    let edge = match pick(draw, ranges.choices("bend.leak.edge")) {
        Some("right") => Edge::Right,
        Some("top") => Edge::Top,
        Some("bottom") => Edge::Bottom,
        _ => Edge::Left,
    };
    let radiance = value(draw, ranges.number("bend.leak.radiance"), 2);
    let spread_frac = free(draw, ranges.number("bend.leak.spread_frac"), 2);
    let colour = draw.weighted(&tuning::LEAK_TINTS);
    let nir = if draw.chance(tuning::LEAK_DARK_NIR) {
        0.0
    } else {
        free(draw, ranges.number("bend.leak.nir"), 2)
    };
    LeakBend {
        edge,
        radiance,
        spread_frac,
        colour,
        nir,
    }
}

/// A gain or slope turned either way of its range's clean end by the severity.
///
/// The destroyed end gives how far: the value is `clean` times or divided by
/// `(destroyed / clean)` raised to the jittered severity.
fn either_way(draw: &mut Draw, number: &Number) -> f64 {
    let t = draw.position();
    let factor = math::powf(number.destroyed / number.clean, t);
    let value = if draw.chance(0.5) {
        number.clean * factor
    } else {
        number.clean / factor
    };
    round(value, 3).clamp(number.min, number.max)
}

fn processor(
    ranges: &Ranges,
    draw: &mut Draw,
    has: &impl Fn(Part) -> bool,
) -> (Option<IspOverride>, Option<Quality>) {
    let mut isp = IspOverride::default();
    let mut jpeg = None;
    if has(Part::WhiteBalance) {
        // Daylight is the camera's own mode, so a daylight roll sets wrong gains.
        match pick(draw, ranges.choices("isp.wb")) {
            Some("auto") => isp.wb = Some(WbMode::Auto),
            Some("servo") => isp.wb = Some(WbMode::Servo),
            _ => {
                isp.wb_r_gain = Some(either_way(draw, ranges.number("isp.wb_r_gain")));
                isp.wb_b_gain = Some(either_way(draw, ranges.number("isp.wb_b_gain")));
            }
        }
    }
    if has(Part::Exposure) {
        isp.ae_mode = Some(match pick_other(draw, ranges.choices("isp.ae_mode")) {
            Some("fixed") => AeMode::Fixed,
            Some("servo") => AeMode::Servo,
            _ => AeMode::Scene,
        });
    }
    if has(Part::Tone) {
        isp.tone_contrast = Some(either_way(draw, ranges.number("isp.tone_contrast")));
        if draw.chance(0.5) {
            isp.tone_toe = Some(value(draw, ranges.number("isp.tone_toe"), 2));
        }
        if draw.chance(0.5) {
            isp.tone_shoulder = Some(value(draw, ranges.number("isp.tone_shoulder"), 2));
        }
    }
    if has(Part::Mosaic) {
        isp.cfa_phase = match pick_other(draw, ranges.choices("isp.cfa_phase")) {
            Some("[1, 0]") => Some([1, 0]),
            Some("[0, 1]") => Some([0, 1]),
            Some("[1, 1]") => Some([1, 1]),
            _ => None,
        };
    }
    if has(Part::Jpeg) {
        jpeg = pick_other(draw, ranges.choices("readout.jpeg")).map(parse::<Quality>);
    }
    if has(Part::Sharpen) {
        isp.sharpen_gain = Some(value(draw, ranges.number("isp.sharpen_gain"), 2));
    }
    let isp = (isp != IspOverride::default()).then_some(isp);
    (isp, jpeg)
}
