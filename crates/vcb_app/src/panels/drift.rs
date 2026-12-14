//! The bender's hands during a video: the preset's `[drift]`.
//!
//! The panel sets the preset's `[drift]` section: how far each knob the preset sets
//! wanders around its value, as a share of the knob's working span, how often the hands
//! take a new heading, and how often a jog flips a switch or moves a probe. Its knobs
//! read their bounds from the core's range table, as every other knob does, and its
//! die rolls the hands alone ([`crate::roll::Scope::Hands`]). A still is one exposure
//! with the knobs where the preset puts them, so with a still loaded the panel is
//! dimmed with a hint, its values kept for a video. During a video the panels above
//! show the preset's own values, the centre of the wander, and this panel lists where
//! the hands held the knobs that moved for the frame on screen ([`moved`]).
//! [`DriftPanel`] keeps the values while the hands are off.

use std::collections::BTreeMap;

use eframe::egui::{Align, Layout, RichText, Ui};
use vcb_core::preset::Drift;
use vcb_core::random::Ranges;
use vcb_core::{Preset, random};

use crate::panels::{self, Ask, Bench, Dial, Edit, PanelId, Scale};
use crate::theme;
use crate::video;

/// The wander knob: a share of each knob's working span, in percent.
pub const WANDER: Dial = Dial::new("drift.wander_frac").shown(Scale::Times(100.0), " %");

/// The speed knob: new headings a second, logarithmic.
pub const SPEED: Dial = Dial::new("drift.speed_hz");

/// The jog-rate knob: jogs a second on average, logarithmic, with zero for none.
pub const JOGS: Dial = Dial::new("drift.jog_hz").zero_reads("none");

/// Every knob of the panel.
pub const DIALS: [Dial; 3] = [WANDER, SPEED, JOGS];

/// Rows of moved knobs the panel lists; the rest are counted.
const MOVED_ROWS: usize = 8;

/// What the bender's hands do, for the die's and the reset's hover texts.
pub const SUBJECT: &str = "the bender's hands";

/// The hands' switch and values.
#[derive(Debug, Clone, PartialEq)]
pub struct DriftPanel {
    /// Whether the hands are on the knobs: the preset has a `[drift]` section.
    pub enabled: bool,
    /// The values, kept while the hands are off.
    pub drift: Drift,
}

impl Default for DriftPanel {
    /// The section's defaults, a tenth of each span at half a hertz without jogs, off.
    fn default() -> Self {
        Self {
            enabled: false,
            drift: Drift::default(),
        }
    }
}

impl DriftPanel {
    /// Sets the panel from `preset`; without a `[drift]` only the switch moves.
    pub fn load(&mut self, preset: &Preset) {
        match preset.drift {
            Some(drift) => {
                self.enabled = true;
                self.drift = drift;
            }
            None => self.enabled = false,
        }
    }

    /// The preset's `[drift]` section; `None` while the hands are off.
    #[must_use]
    pub fn section(&self) -> Option<Drift> {
        self.enabled.then_some(self.drift)
    }

    /// Writes the panel into `preset`.
    pub fn apply(&self, preset: &mut Preset) {
        preset.drift = self.section();
    }

    /// Draws the panel for `take`, the source in front of the lens and the frame on screen.
    pub fn show(&mut self, ui: &mut Ui, bench: &mut Bench<'_>, take: &Take<'_>) -> Edit {
        let mut edit = Edit::default();
        if bench.reveals(panels::Target::Panel(PanelId::Drift)) {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
        ui.horizontal(|ui| {
            panels::title(ui, PanelId::Drift.title());
            panels::tools_for(ui, bench, SUBJECT, Ask::RollHands, Ask::ResetHands);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let hover = "The bender's hands on the knobs during a video: off or on";
                edit.record(&panels::power(ui, &mut self.enabled, hover));
                ui.label(
                    RichText::new(if self.enabled {
                        "hands on"
                    } else {
                        "hands off"
                    })
                    .small()
                    .color(theme::label_colour(self.enabled)),
                )
                .on_hover_text(hover);
            });
        });
        ui.scope(|ui| {
            if !(self.enabled && take.video) {
                ui.multiply_opacity(panels::OFF_OPACITY);
            }
            panels::grid(ui, "drift", |ui| {
                let drift = &mut self.drift;
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Wander",
                    "How far each knob the preset sets wanders either way, as a share of its working span: from where its look starts to where it buries the scene, on the knob's own scale. A knob at zero, a value left to the camera and a bend that is off never move",
                    &mut drift.wander_frac,
                    &bench.knob(&WANDER),
                );
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Speed",
                    "How often the hands take a new heading: each knob passes a new random point every 1 / speed seconds and moves smoothly between them, so most of its motion lies below this rate",
                    &mut drift.speed_hz,
                    &bench.knob(&SPEED),
                );
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Jogs",
                    "Mean rate of jogs: now and then a hand flips one switch (a source pin's DIP switch, the target, the gate function, the pot's node, the common bus, an oscillator's waveform) or moves one memory fault's probe. A jog changes the circuit at once, so keep it rare: at one a second a divider becomes another bend within a second",
                    &mut drift.jog_hz,
                    &bench.knob(&JOGS),
                );
            });
            panels::hint(ui, &summary(&self.drift));
        });
        if !take.video {
            panels::hint(
                ui,
                "A still is one exposure with the knobs where the preset puts them, so the hands have nothing to move. Open a video: play, the scrubber and the video export move the knobs as vcb render-video does.",
            );
        } else if !self.enabled {
            panels::hint(
                ui,
                "Switch the hands on, or roll them with the die, to move the knobs during the video.",
            );
        } else {
            held(ui, take.hold);
        }
        edit
    }
}

/// What the drift panel knows of the take: a video or a still, and the frame on screen.
#[derive(Debug, Clone, Copy, Default)]
pub struct Take<'a> {
    /// Whether a video is in front of the lens.
    pub video: bool,
    /// The frame on screen's time into the video and the knobs the hands moved for it.
    pub hold: Option<(f64, &'a [Moved])>,
}

/// One value the hands moved for a frame: the field, the preset's value and the held one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// The field's path in the preset file after `bend.`, such as `rail.load_ma`.
    pub field: String,
    /// The preset's value, with its unit.
    pub set: String,
    /// Where the hands held it, with its unit.
    pub held: String,
}

/// The values that differ between `set`, a preset, and `held`, the same preset in the hands.
///
/// Each value is named by its path in the preset file (an element of a list by its
/// place, `memory.faults[0].on_frac`) and written with three significant digits and
/// the unit `ranges` gives its field; in file order.
#[must_use]
pub fn moved(set: &Preset, held: &Preset, ranges: &Ranges) -> Vec<Moved> {
    let (Ok(set_value), Ok(held_value)) = (toml::Value::try_from(set), toml::Value::try_from(held))
    else {
        return Vec::new();
    };
    let (mut before, mut after) = (BTreeMap::new(), BTreeMap::new());
    leaves("", &set_value, &mut before);
    leaves("", &held_value, &mut after);
    let mut keys: Vec<&String> = before.keys().chain(after.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|key| before.get(*key) != after.get(*key))
        .map(|key| {
            let unit = ranges.get(&unindexed(key)).map_or("", random::Range::unit);
            let show =
                |value: Option<&toml::Value>| value.map_or("–".to_owned(), |v| text(v, unit));
            Moved {
                field: key.strip_prefix("bend.").unwrap_or(key).to_owned(),
                set: show(before.get(key)),
                held: show(after.get(key)),
            }
        })
        .collect()
}

/// Collects the leaves of `value` under `key`: tables extend the key, lists index it.
fn leaves(key: &str, value: &toml::Value, out: &mut BTreeMap<String, toml::Value>) {
    match value {
        toml::Value::Table(table) => {
            for (name, value) in table {
                let joined = if key.is_empty() {
                    name.clone()
                } else {
                    format!("{key}.{name}")
                };
                leaves(&joined, value, out);
            }
        }
        toml::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                leaves(&format!("{key}[{index}]"), item, out);
            }
        }
        leaf => {
            out.insert(key.to_owned(), leaf.clone());
        }
    }
}

/// `key` without the places of list elements: the range table's key of the field.
///
/// `bend.memory.faults[0].pin` is `bend.memory.faults.pin`, and an element of a list
/// of numbers shares its list's range, `bend.optics.decentre_frac`.
fn unindexed(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut depth = 0;
    for c in key.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// A leaf's value as the panel lists it, a number with three significant digits and `unit`.
fn text(value: &toml::Value, unit: &str) -> String {
    let number = match value {
        toml::Value::Float(number) => *number,
        toml::Value::Integer(number) => *number as f64,
        toml::Value::Boolean(on) => return if *on { "on" } else { "off" }.to_owned(),
        toml::Value::String(text) => return text.clone(),
        other => return other.to_string(),
    };
    let digits = panels::significant(number, 3);
    if unit.is_empty() {
        digits
    } else {
        format!("{digits} {unit}")
    }
}

/// Lists where the hands held the knobs that moved for the frame on screen.
fn held(ui: &mut Ui, hold: Option<(f64, &[Moved])>) {
    let Some((time_s, moved)) = hold else {
        return;
    };
    let at = video::timecode(time_s);
    if moved.is_empty() {
        panels::hint(
            ui,
            &format!(
                "At {at} the knobs are where the preset puts them; the take starts there and the hands move them from it."
            ),
        );
        return;
    }
    panels::section(ui, &format!("At {at} the hands hold"));
    panels::grid(ui, "drift-held", |ui| {
        for row in moved.iter().take(MOVED_ROWS) {
            let hover = format!(
                "{}: {} in the preset, {} in the hands for this frame",
                row.field, row.set, row.held
            );
            panels::row_label(ui, &row.field).on_hover_text(&hover);
            ui.label(RichText::new(&row.held).color(theme::ACCENT))
                .on_hover_text(&hover);
            ui.label(RichText::new(format!("set {}", row.set)).color(theme::TEXT_WEAK))
                .on_hover_text(&hover);
            ui.end_row();
        }
    });
    if moved.len() > MOVED_ROWS {
        panels::hint(ui, &format!("and {} more values", moved.len() - MOVED_ROWS));
    }
    panels::hint(
        ui,
        "The panels above keep the preset's own values, the centre of the wander.",
    );
}

/// Says in words how `drift` moves the knobs, as `vcb inspect` does.
#[must_use]
pub fn summary(drift: &Drift) -> String {
    if drift.is_inert() {
        return "The knobs hold still: no wander and no jogs.".to_owned();
    }
    let wander = if drift.wander_frac > 0.0 {
        format!(
            "The knobs wander {} % of their span, a new heading every {} s",
            short(drift.wander_frac * 100.0),
            short(1.0 / drift.speed_hz)
        )
    } else {
        "The knobs hold still".to_owned()
    };
    let jogs = if drift.jog_hz > 0.0 {
        format!("a jog every {} s on average", short(1.0 / drift.jog_hz))
    } else {
        "no jogs".to_owned()
    };
    format!("{wander}; {jogs}.")
}

/// Writes `value` with at most two decimals, without trailing zeros.
fn short(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}
