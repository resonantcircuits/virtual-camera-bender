//! Camera names and one-line descriptions of rolled presets.

use crate::Preset;
use crate::afe::Wave;
use crate::bus::{Function, Target};
use crate::codec::Quality;
use crate::isp::{AeMode, WbMode};
use crate::preset::{Edge, FaultKind};
use crate::random::draw::{self, Draw};
use crate::random::{Band, tuning};

/// Longest description in characters, as [`Preset::validate`] accepts it.
const MAX_DESCRIPTION: usize = 200;

/// What separates a rolled preset's name from the rest of its description.
const SEPARATOR: &str = ": ";

/// Longest name [`name`] reads back, in characters.
const MAX_NAME: usize = 40;

/// Adjectives of a gentle camera's name.
///
/// None names a fault the camera may not have (a hum, a leak), since the description
/// that follows says what is wrong.
const GENTLE_WORDS: [&str; 10] = [
    "Tired", "Foggy", "Loose", "Dusty", "Sleepy", "Faded", "Wobbly", "Rusty", "Drowsy", "Musty",
];

/// Adjectives of a broken camera's name.
const BROKEN_WORDS: [&str; 10] = [
    "Bent", "Cracked", "Glitched", "Dented", "Twitchy", "Scorched", "Bruised", "Haunted",
    "Rattled", "Warped",
];

/// Adjectives of a wrecked camera's name.
const WRECKED_WORDS: [&str; 10] = [
    "Shorted",
    "Fried",
    "Molten",
    "Dead",
    "Gutted",
    "Blown",
    "Feral",
    "Possessed",
    "Cooked",
    "Mangled",
];

/// The second word of a camera's name, as the legacy's cores: what the camera is.
///
/// Words for the whole camera, not its parts, so a name never repeats a part the
/// description names (`"Loose Lens-24: a decentred lens"`).
const CAMERA_WORDS: [&str; 12] = [
    "Pocket", "Digicam", "Compact", "Shooter", "Snapper", "Clicker", "Brick", "Eye", "Box", "Zoom",
    "Cam", "Snapshot",
];

/// Draws a camera's name for the roll of `seed` at `severity`: two words and a number.
///
/// The adjective comes from the word list of the severity's band, so the name hints at
/// how badly the camera is bent: `"Sleepy Compact-12"`, `"Molten Eye-03"`.
pub(crate) fn draw(seed: u64, severity: f64) -> String {
    let mut draw = Draw::new(
        draw::stream_seed(seed, "random.name"),
        severity,
        Band::Explore,
    );
    let words: &[&str] = match tuning::NAME_STEPS
        .iter()
        .filter(|&&step| severity >= step)
        .count()
    {
        0 => &GENTLE_WORDS,
        1 => &BROKEN_WORDS,
        _ => &WRECKED_WORDS,
    };
    let mut index = |len: usize| ((draw.unit() * len as f64) as usize).min(len - 1);
    let adjective = words[index(words.len())];
    let camera = CAMERA_WORDS[index(CAMERA_WORDS.len())];
    let number = 1 + index(99);
    format!("{adjective} {camera}-{number:02}")
}

/// Returns the name of a rolled preset: its description's text before the first `": "`.
///
/// A name is what the roller draws, words ending in a hyphen and a number
/// (`"Dusty Box-41"`), at most 40 characters. `None` if the preset has no description
/// or it does not start with a name, as a hand-written description's opening phrase
/// does not (`"The camera as built: nothing bent."`).
///
/// # Examples
///
/// ```
/// use vcb_core::Preset;
/// use vcb_core::random;
///
/// let mut preset = Preset::new("a520");
/// preset.description = Some("Dusty Box-41: a sagging rail.".to_owned());
/// assert_eq!(random::name(&preset), Some("Dusty Box-41"));
/// preset.description = Some("A sagging supply rail: breathing bright bands.".to_owned());
/// assert_eq!(random::name(&preset), None);
/// ```
#[must_use]
pub fn name(preset: &Preset) -> Option<&str> {
    let (name, _) = preset.description.as_deref()?.split_once(SEPARATOR)?;
    let (words, number) = name.rsplit_once('-')?;
    let named = !words.trim().is_empty()
        && !number.is_empty()
        && number.chars().all(|c| c.is_ascii_digit())
        && name.chars().count() <= MAX_NAME;
    named.then_some(name)
}

/// Returns a file stem for a rolled preset: the camera and the name, lower case and hyphenated.
///
/// `"a520-dusty-box-41"` for `"Dusty Box-41"` on the A520, the shipped presets' form;
/// `None` without a name.
///
/// # Examples
///
/// ```
/// use vcb_core::Preset;
/// use vcb_core::random;
///
/// let mut preset = Preset::new("a520");
/// preset.description = Some("Dusty Box-41: a sagging rail.".to_owned());
/// assert_eq!(random::file_stem(&preset).as_deref(), Some("a520-dusty-box-41"));
/// ```
#[must_use]
pub fn file_stem(preset: &Preset) -> Option<String> {
    let name = name(preset)?;
    let mut stem = String::with_capacity(preset.camera.len() + name.len() + 1);
    for c in preset
        .camera
        .chars()
        .chain(std::iter::once('-'))
        .chain(name.chars())
    {
        if c.is_ascii_alphanumeric() {
            stem.push(c.to_ascii_lowercase());
        } else if !stem.ends_with('-') && !stem.is_empty() {
            stem.push('-');
        }
    }
    Some(stem.trim_end_matches('-').to_owned())
}

/// Writes a one-line description of `preset` that starts with `name`.
///
/// The line says what is wrong with each part of the camera the preset bends, in signal
/// order and in a photographer's words, naming each part once, and keeps as many as
/// fit in the 200 characters a description may hold: `"Dusty Box-41: a sensor heated
/// to 118 °C and a sagging supply rail with 12 Hz ripple."`. It reads the preset
/// alone, so it describes a hand-edited or re-rolled preset as well as a fresh roll.
///
/// # Examples
///
/// ```
/// use vcb_core::Preset;
/// use vcb_core::preset::SerialBend;
/// use vcb_core::random;
///
/// let mut preset = Preset::new("a520");
/// preset.bend.serial = Some(SerialBend::default());
/// let line = random::describe(&preset, "Dusty Box-41");
/// assert_eq!(line, "Dusty Box-41: a noisy serial link.");
/// ```
#[must_use]
pub fn describe(preset: &Preset, name: &str) -> String {
    let phrases = phrases(preset);
    if phrases.is_empty() {
        return fit(format!("{name}{SEPARATOR}the camera as built."));
    }
    for count in (1..=phrases.len()).rev() {
        let text = format!("{name}{SEPARATOR}{}.", join(&phrases[..count]));
        if text.chars().count() <= MAX_DESCRIPTION {
            return text;
        }
    }
    fit(format!("{name}{SEPARATOR}{}.", phrases[0]))
}

/// Cuts `text` to the longest description the preset accepts.
fn fit(text: String) -> String {
    if text.chars().count() <= MAX_DESCRIPTION {
        text
    } else {
        text.chars().take(MAX_DESCRIPTION).collect()
    }
}

/// Joins phrases as a list: `a`, `a and b`, `a, b and c`.
fn join(phrases: &[String]) -> String {
    match phrases {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// The phrases of every section `preset` sets, in signal order.
fn phrases(preset: &Preset) -> Vec<String> {
    let bend = &preset.bend;
    let mut phrases = Vec::new();
    light_phrases(preset, &mut phrases);
    sensor_phrases(preset, &mut phrases);
    if let Some(clocks) = &bend.clocks {
        let mut faults = Vec::new();
        if clocks.cte.is_some() {
            faults.push("smeared charge");
        }
        if clocks.v_pulse_drop_hz > 0.0 {
            faults.push("stalled rows");
        }
        if clocks.h_glitch_hz > 0.0 {
            faults.push("sheared bands");
        }
        let faults: Vec<String> = faults.into_iter().map(str::to_owned).collect();
        phrases.push(if faults.is_empty() {
            "tampered readout clocks".to_owned()
        } else {
            format!("readout clocks with {}", join(&faults))
        });
    }
    if let Some(reset) = &bend.reset {
        phrases.push(
            match (reset.drop_hz > 0.0, reset.reset_frac < 1.0) {
                (true, true) => "a weak, flaky reset gate",
                (true, false) => "a flaky reset gate",
                (false, true) => "a weak reset gate",
                (false, false) => "a reset gate rewired",
            }
            .to_owned(),
        );
    }
    afe_phrases(preset, &mut phrases);
    if bend.serial.is_some() {
        phrases.push("a noisy serial link".to_owned());
    }
    supply_phrases(preset, &mut phrases);
    bus_phrases(preset, &mut phrases);
    memory_phrases(preset, &mut phrases);
    processor_phrases(preset, &mut phrases);
    phrases
}

/// The phrases of the light's path: the IR-cut filter, the lens and the leak.
fn light_phrases(preset: &Preset, phrases: &mut Vec<String>) {
    let bend = &preset.bend;
    if let Some(optics) = &bend.optics {
        let pulled = optics.ir_cut_pulled_frac;
        if pulled >= 0.95 {
            phrases.push("the IR-cut filter removed".to_owned());
        } else if pulled > 0.0 {
            phrases.push(format!(
                "the IR-cut filter slid {:.0} % aside",
                pulled * 100.0
            ));
        }
        if optics.lateral_ca_frac.is_some() || optics.decentre_frac != [0.0, 0.0] {
            phrases.push("a decentred lens".to_owned());
        }
    }
    if let Some(leak) = &bend.leak {
        let edge = match leak.edge {
            Edge::Left => "left",
            Edge::Right => "right",
            Edge::Top => "top",
            Edge::Bottom => "bottom",
        };
        let tint = tuning::LEAK_TINTS
            .iter()
            .position(|&(colour, _)| same_colour(colour, leak.colour));
        let through = match tint {
            Some(1) => " through red plastic",
            Some(2) => " through amber plastic",
            Some(3) => " through blue plastic",
            _ => "",
        };
        phrases.push(format!("a light leak from the {edge}{through}"));
    }
}

/// The phrases of the supply rail and the pixel clock that may follow it.
fn supply_phrases(preset: &Preset, phrases: &mut Vec<String>) {
    let bend = &preset.bend;
    if let Some(rail) = &bend.rail {
        let sagging = rail.load_ma > 0.0 || rail.source_ohm.is_some();
        let mut with = Vec::new();
        if rail.ripple_mv > 0.0 {
            with.push(format!("{} ripple", frequency(rail.ripple_hz)));
        }
        if rail.spike_ma > 0.0 && rail.spike_hz > 0.0 {
            with.push("load spikes".to_owned());
        }
        let base = if sagging {
            "a sagging supply rail"
        } else {
            "the supply rail"
        };
        phrases.push(if with.is_empty() {
            base.to_owned()
        } else {
            format!("{base} with {}", join(&with))
        });
    }
    if let Some(clock) = &bend.clock {
        // The rail's phrase comes first and names the supply.
        let rippling = bend.rail.map(|rail| rail.ripple_mv > 0.0);
        phrases.push(
            match (rippling, clock.drift_ppm > 0.0) {
                (Some(true), _) => "a pixel clock following the ripple",
                (Some(false), _) => "a pixel clock following the supply",
                (None, true) => "a wandering pixel clock",
                (None, false) => "a detuned pixel clock",
            }
            .to_owned(),
        );
    }
}

/// One phrase for the sensor: its heat, its substrate bias and its defects together.
fn sensor_phrases(preset: &Preset, phrases: &mut Vec<String>) {
    let exposure = preset.sensor.and_then(|sensor| sensor.exposure_s);
    let Some(sensor) = &preset.bend.sensor else {
        if let Some(exposure) = exposure {
            phrases.push(format!("{} exposure", article(&exposure_text(exposure))));
        }
        return;
    };
    let mut how = Vec::new();
    if let Some(temperature) = sensor.temperature_c {
        how.push(format!("heated to {temperature:.0} °C"));
    }
    if let Some(bias) = sensor.substrate_v {
        how.push(match exposure {
            Some(exposure) => format!(
                "biased to {bias:.1} V under {} exposure",
                article(&exposure_text(exposure))
            ),
            None => format!("biased to {bias:.1} V"),
        });
    } else if let Some(exposure) = exposure {
        how.push(format!(
            "under {} exposure",
            article(&exposure_text(exposure))
        ));
    }
    let defects = sensor.has_defects().then(|| {
        let columns = sensor.dead_columns_per_mpix
            + sensor.hot_columns_per_mpix
            + sensor.trap_columns_per_mpix;
        let clusters = sensor.dead_clusters_per_mpix + sensor.hot_clusters_per_mpix;
        match (columns > 0.0, clusters > 0.0) {
            (true, true) => "bad columns and clusters",
            (true, false) => "bad columns",
            _ => "bad clusters",
        }
    });
    let phrase = match (how.is_empty(), defects) {
        (true, Some(defects)) => format!("a sensor with {defects}"),
        (false, Some(defects)) => format!("a sensor {} with {defects}", join(&how)),
        (false, None) => format!("a sensor {}", join(&how)),
        (true, None) => return,
    };
    phrases.push(phrase);
}

fn afe_phrases(preset: &Preset, phrases: &mut Vec<String>) {
    let Some(afe) = &preset.bend.afe else {
        return;
    };
    if let Some(inject) = &afe.inject {
        let hz = frequency(inject.freq_hz);
        phrases.push(match inject.wave {
            Wave::Sine if inject.freq_hz <= 60.0 => format!("{} hum in the AFE", article(&hz)),
            Wave::Sine => format!("{} sine in the AFE", article(&hz)),
            Wave::Square => format!("{} square wave in the AFE", article(&hz)),
            Wave::Saw => format!("{} sawtooth in the AFE", article(&hz)),
            Wave::Noise => format!("{hz} noise in the AFE"),
        });
    }
    if afe.gain_mod.is_some() {
        phrases.push("pumping gain".to_owned());
    }
    if afe.cds_lag_px > 0.0 && afe.cds_mix > 0.0 {
        phrases.push(format!(
            "the reset level sampled {:.0} pixels late",
            afe.cds_lag_px
        ));
    }
}

fn bus_phrases(preset: &Preset, phrases: &mut Vec<String>) {
    let Some(bus) = &preset.bend.bus else {
        return;
    };
    let pins: Vec<String> = bus
        .source_pins
        .iter()
        .map(|pin| format!("D{pin}"))
        .collect();
    let target = match bus.target {
        Target::Pin(pin) => format!("D{pin}"),
        Target::Gnd => "ground".to_owned(),
    };
    let via = match bus.function {
        Function::Bypass => format!("{} capacitor", article(&capacitance(bus.cap_uf))),
        Function::Invert => "an inverter".to_owned(),
        Function::Divide => "a divider".to_owned(),
    };
    let common = if bus.common_bus {
        " on a common bus"
    } else {
        ""
    };
    phrases.push(format!(
        "{} bridged into {target} through {via}{common}",
        join(&pins)
    ));
}

/// One phrase for the frame buffer: its faulty pins, its heat and the JPEG in its reach.
fn memory_phrases(preset: &Preset, phrases: &mut Vec<String>) {
    let Some(memory) = &preset.bend.memory else {
        return;
    };
    let fault = |letter: char, pin: u8, kind: FaultKind, with: Option<u8>, marginal: bool| {
        let what = match (kind, with, marginal) {
            (FaultKind::Bridge, Some(with), false) => format!("bridged to {letter}{with}"),
            (FaultKind::Bridge, Some(with), true) => format!("flickering into {letter}{with}"),
            (FaultKind::Low, _, false) => "stuck low".to_owned(),
            (FaultKind::Low, _, true) => "flickering low".to_owned(),
            (_, _, false) => "stuck high".to_owned(),
            (_, _, true) => "flickering high".to_owned(),
        };
        format!("{letter}{pin} {what}")
    };
    let faults: Vec<String> = memory
        .faults
        .iter()
        .map(|f| fault('a', f.pin, f.kind, f.with, f.on_frac.is_some()))
        .chain(
            memory
                .data_faults
                .iter()
                .map(|f| fault('d', f.pin, f.kind, f.with, f.on_frac.is_some())),
        )
        .collect();
    let pins = match faults.as_slice() {
        [] => None,
        [only] => Some(format!("pin {only}")),
        [first, second] => Some(format!("pins {first} and {second}")),
        many => Some(format!("{} faulty pins", many.len())),
    };
    let heat = memory
        .temperature_c
        .map(|temperature| format!("at {temperature:.0} °C"));
    let mut phrase = match (heat, pins) {
        (Some(heat), Some(pins)) => format!("a memory chip {heat} with {pins}"),
        (Some(heat), None) => format!("a memory chip {heat}"),
        (None, Some(pins)) => format!("memory {pins}"),
        (None, None) => "the frame buffer in play".to_owned(),
    };
    if memory.reaches_jpeg {
        phrase.push_str(" under the saved JPEG");
    }
    phrases.push(phrase);
}

fn processor_phrases(preset: &Preset, phrases: &mut Vec<String>) {
    if let Some(isp) = &preset.isp {
        match isp.wb {
            Some(WbMode::Auto) => phrases.push("auto white balance".to_owned()),
            Some(WbMode::Servo) => phrases.push("a hunting white balance".to_owned()),
            _ if isp.wb_r_gain.is_some() || isp.wb_b_gain.is_some() => {
                phrases.push("a wrong white balance".to_owned());
            }
            _ => {}
        }
        match isp.ae_mode {
            Some(AeMode::Scene) => phrases.push("auto exposure".to_owned()),
            Some(AeMode::Servo) => phrases.push("a hunting exposure".to_owned()),
            _ => {}
        }
        match isp.tone_contrast {
            Some(contrast) if contrast > 1.0 => phrases.push("harsh contrast".to_owned()),
            Some(_) => phrases.push("flat contrast".to_owned()),
            None if isp.tone_toe.is_some() || isp.tone_shoulder.is_some() => {
                phrases.push("a reshaped tone curve".to_owned());
            }
            None => {}
        }
        match isp.cfa_phase {
            Some([1, 1]) => phrases.push("red and blue swapped".to_owned()),
            Some([0, 0]) | None => {}
            Some(_) => phrases.push("a misaligned colour mosaic".to_owned()),
        }
        if isp.sharpen_gain.is_some() {
            phrases.push("oversharpened edges".to_owned());
        }
    }
    match preset.readout.jpeg {
        Some(Quality::Normal) => phrases.push("JPEG at normal quality".to_owned()),
        Some(Quality::Fine) => phrases.push("JPEG at fine quality".to_owned()),
        Some(Quality::Superfine) => phrases.push("JPEG at superfine quality".to_owned()),
        None => {}
    }
}

/// `quantity` with its indefinite article, as it is read aloud: `"a 50 Hz"`, `"an 8.6 kHz"`.
///
/// "An" before a number read starting with a vowel sound: eight, eleven, eighteen,
/// eighty, eight hundred and the thousands of those.
fn article(quantity: &str) -> String {
    let digits: String = quantity.chars().take_while(char::is_ascii_digit).collect();
    let an = match digits.len() {
        2 | 5 => digits.starts_with('8') || digits.starts_with("11") || digits.starts_with("18"),
        _ => digits.starts_with('8'),
    };
    if an {
        format!("an {quantity}")
    } else {
        format!("a {quantity}")
    }
}

/// Whether two colours are the same, within rounding.
fn same_colour(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

/// A frequency for a description, two or three digits: `"50 Hz"`, `"1.2 kHz"`, `"36 kHz"`, `"13.4 MHz"`.
fn frequency(hz: f64) -> String {
    let (value, unit) = if hz >= 1e6 {
        (hz * 1e-6, "MHz")
    } else if hz >= 1e3 {
        (hz * 1e-3, "kHz")
    } else {
        (hz, "Hz")
    };
    if value >= 10.0 {
        format!("{value:.0} {unit}")
    } else {
        format!("{value:.1} {unit}")
    }
}

/// A capacitance for a description: `"1 µF"`, `"22 nF"`.
fn capacitance(uf: f64) -> String {
    if uf >= 1.0 {
        format!("{uf:.0} µF")
    } else if uf >= 0.1 {
        format!("{uf:.1} µF")
    } else {
        format!("{:.0} nF", uf * 1e3)
    }
}

/// An exposure time for a description: `"1/13 s"`, `"0.5 s"`.
fn exposure_text(seconds: f64) -> String {
    if seconds < 0.4 {
        format!("1/{:.0} s", 1.0 / seconds)
    } else {
        format!("{seconds:.1} s")
    }
}
