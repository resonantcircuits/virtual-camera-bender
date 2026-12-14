//! The clock bend: a lossy charge transfer and faults on the CCD's transfer clocks.
//!
//! The panel sets the preset's `[bend.clocks]` section. The charge-transfer
//! efficiency is shown as the charge lost per transfer in parts per million and
//! stored as `cte`; left at the camera's value it is not written. Vertical clock
//! faults (stalls and double pulses) and horizontal register glitches come at mean
//! rates per second of readout, with their length in native lines and their shift as
//! a percentage of the line. [`ClocksPanel`] keeps the values while the bend is off.

use eframe::egui::Ui;
use vcb_core::preset::ClockBend;
use vcb_core::{Camera, Preset, Timing};

use crate::panels::{self, Bench, Block, Dial, Edit, Scale};

/// The transfer-loss knob: parts per million lost per transfer, logarithmic, stored as `cte`.
///
/// The A520's CCD loses about 10 ppm; at 1000 ppm a packet that crosses the whole array
/// leaves about 1.7 lines of trail, at 100 000 ppm a melt of some 190 lines.
pub const LOSS: Dial = Dial::new("bend.clocks.cte").shown(Scale::LossPpm, " ppm");

/// The vertical fault-rate knob: logarithmic, with zero for none.
pub const V_RATE: Dial = Dial::new("bend.clocks.v_pulse_drop_hz");

/// The stall-length knob: native lines, logarithmic.
pub const STALL: Dial = Dial::new("bend.clocks.v_stall_lines");

/// The horizontal glitch-rate knob: logarithmic, with zero for none.
pub const H_RATE: Dial = Dial::new("bend.clocks.h_glitch_hz");

/// The glitch-shift knob: up to the whole line, in percent.
pub const SHIFT: Dial = Dial::new("bend.clocks.h_shift_frac")
    .shown(Scale::Times(100.0), " % of line")
    .decimals(0);

/// Every knob of the panel.
pub const DIALS: [Dial; 5] = [LOSS, V_RATE, STALL, H_RATE, SHIFT];

/// The clock bend's switch and values.
#[derive(Debug, Clone, PartialEq)]
pub struct ClocksPanel {
    /// Whether the bend is patched in.
    pub enabled: bool,
    /// The values, kept while the bend is off.
    pub bend: ClockBend,
}

impl Default for ClocksPanel {
    /// A visibly melting transfer with occasional faults, switched off.
    fn default() -> Self {
        Self {
            enabled: false,
            bend: ClockBend {
                cte: Some(0.998),
                v_pulse_drop_hz: 2.0,
                h_glitch_hz: 1.0,
                ..ClockBend::default()
            },
        }
    }
}

impl ClocksPanel {
    /// The panel showing `preset`'s clock bend, or the default values switched off.
    #[must_use]
    pub fn from_preset(preset: &Preset) -> Self {
        let mut panel = Self::default();
        panel.load(preset);
        panel
    }

    /// Sets the panel from `preset`; without a clock bend only the switch moves.
    pub fn load(&mut self, preset: &Preset) {
        match &preset.bend.clocks {
            Some(bend) => {
                self.enabled = true;
                self.bend = bend.clone();
            }
            None => self.enabled = false,
        }
    }

    /// The preset's `[bend.clocks]` section; `None` while the bend is off.
    #[must_use]
    pub fn bend(&self) -> Option<ClockBend> {
        self.enabled.then(|| self.bend.clone())
    }

    /// Writes the panel into `preset`.
    pub fn apply(&self, preset: &mut Preset) {
        preset.bend.clocks = self.bend();
    }

    /// Draws the panel; `timing` is the readout of the current scene, if known.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        bench: &mut Bench<'_>,
        camera: &Camera,
        timing: Option<&Timing>,
    ) -> Edit {
        let mut edit = Edit::default();
        edit.record(&panels::plain_bend_header(
            ui,
            bench,
            Block::Clocks,
            &mut self.enabled,
            "Bend the CCD's transfer clocks",
        ));
        ui.scope(|ui| {
            if !self.enabled {
                ui.multiply_opacity(panels::OFF_OPACITY);
            }
            let bend = &mut self.bend;
            panels::grid(ui, "clocks", |ui| {
                panels::override_row(
                    ui,
                    &mut edit,
                    "Transfer loss",
                    "Charge left behind per vertical transfer (1 - CTE); trails grow along the readout",
                    &mut bend.cte,
                    bench.default(&LOSS),
                    &bench.knob(&LOSS),
                );
                let cte = bend.cte.unwrap_or(camera.sensor.cte);
                panels::hint_row(
                    ui,
                    &format!(
                        "Trail of {} lines from the far edge",
                        panels::significant(trail_lines(cte, camera.sensor.native_height), 2)
                    ),
                );
                panels::knob_row(
                    ui,
                    &mut edit,
                    "V pulse drops",
                    "Mean rate of vertical clock faults: stalls repeat rows, double pulses skip them",
                    &mut bend.v_pulse_drop_hz,
                    &bench.knob(&V_RATE),
                );
                if let Some(timing) = timing {
                    panels::hint_row(ui, &per_frame(bend.v_pulse_drop_hz, timing));
                }
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Stall length",
                    "Mean length of a vertical fault in lines of the full-size sensor",
                    &mut bend.v_stall_lines,
                    &bench.knob(&STALL),
                );
                panels::knob_row(
                    ui,
                    &mut edit,
                    "H glitches",
                    "Mean rate of horizontal register glitches, each a band of shifted lines",
                    &mut bend.h_glitch_hz,
                    &bench.knob(&H_RATE),
                );
                if let Some(timing) = timing {
                    panels::hint_row(ui, &per_frame(bend.h_glitch_hz, timing));
                }
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Glitch shift",
                    "Largest sideways shift of a glitch band, with wraparound",
                    &mut bend.h_shift_frac,
                    &bench.knob(&SHIFT),
                );
            });
        });
        edit
    }
}

/// Mean trail, in lines, of a packet that crosses `transfers` transfers at efficiency `cte`.
#[must_use]
pub fn trail_lines(cte: f64, transfers: u32) -> f64 {
    f64::from(transfers) * (1.0 - cte) / cte.max(f64::EPSILON)
}

/// "About n per frame" for a fault rate at the readout's frame period.
fn per_frame(rate_hz: f64, timing: &Timing) -> String {
    format!(
        "About {} per frame",
        panels::significant(rate_hz * timing.frame_period_s, 2)
    )
}
