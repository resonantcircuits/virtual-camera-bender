//! The optics bend: the IR-cut filter slid off the sensor, the scene's estimated infrared, the lens.
//!
//! The panel sets the preset's `[bend.optics]` section. The power switch seats or pulls
//! the filter; the knob says how far it has slid off, from the top, as a percentage of
//! the frame height, its shadow edge as soft as the camera's `[lens]
//! filter_edge_blur_frac` makes it. Below, under "Scene infrared, estimated", the
//! estimator of the scene's near infrared: an RGB photo records nothing beyond 700 nm,
//! so the infrared is guessed from each pixel's linear colour, a weighted sum of red,
//! green and blue scaled by an overall level, and raised on foliage only on the
//! explicit assumption that green means chlorophyll. Weights and factors are
//! dimensionless, shown as factors with two decimals.
//!
//! Last, the "Lens" block with its own switch, the lens as the factory built it or
//! reassembled: the lateral colour of the red and blue images, each dimmed at the
//! camera's `[lens] lateral_ca_frac` until moved, in percent of the half diagonal, the
//! figure a lens test reports, and the optical axis moved off the frame's centre by a
//! decentred element, in percent of the half width and height. A readout shows how far
//! each colour lands from green at the far corner, in photosites of the native sensor.
//! The two switches share the section: a lens reassembled with the filter seated writes
//! `ir_cut_pulled_frac = 0`, since the section's default pulls the filter, so the lens
//! knobs never move the filter. [`OpticsPanel`] keeps every value while its switch is
//! off.

use eframe::egui::Ui;
use vcb_core::preset::OpticsBend;
use vcb_core::{Camera, Preset, math};

use crate::panels::{self, Bench, Block, Dial, Edit, Scale};

/// The filter knob: 0 to 100 % of the frame height slid off, from the top.
pub const PULLED: Dial = Dial::new("bend.optics.ir_cut_pulled_frac")
    .shown(Scale::Times(100.0), " % of height")
    .decimals(0);

/// The overall infrared level knob: times the visible level of a grey surface.
pub const LEVEL: Dial = Dial::new("bend.optics.nir_scale").unit(" ×").decimals(2);

/// The foliage knob: chlorophyll's infrared in multiples of its visible green.
pub const FOLIAGE: Dial = Dial::new("bend.optics.foliage_nir").unit(" ×").decimals(2);

/// The weight knobs: each channel's share of the infrared, red, green and blue.
pub const WEIGHT: [Dial; 3] = [
    Dial::new("bend.optics.nir_weights[0]")
        .unit(" ×")
        .decimals(2),
    Dial::new("bend.optics.nir_weights[1]")
        .unit(" ×")
        .decimals(2),
    Dial::new("bend.optics.nir_weights[2]")
        .unit(" ×")
        .decimals(2),
];

/// The lateral colour knobs, red and blue against green, in percent of the half diagonal at the corner.
///
/// Lens tests grade above 0.15 % as severe; 2 % is a lens with an element missing. The
/// unit reads "% at corner", short enough for the panel's column; the tooltip names
/// the half diagonal.
pub const LATERAL_CA: [Dial; 2] = [
    Dial::new("bend.optics.lateral_ca_frac[0]")
        .shown(Scale::Times(100.0), " % at corner")
        .decimals(2),
    Dial::new("bend.optics.lateral_ca_frac[1]")
        .shown(Scale::Times(100.0), " % at corner")
        .decimals(2),
];

/// The decentring knob across the frame: percent of the half width.
pub const DECENTRE_X: Dial = Dial::new("bend.optics.decentre_frac[0]")
    .shown(Scale::Times(100.0), " % of half width")
    .decimals(0);

/// The decentring knob down the frame: percent of the half height.
pub const DECENTRE_Y: Dial = Dial::new("bend.optics.decentre_frac[1]")
    .shown(Scale::Times(100.0), " % of half height")
    .decimals(0);

/// Every knob of the panel's two blocks.
pub const DIALS: [Dial; 10] = [
    PULLED,
    LEVEL,
    FOLIAGE,
    WEIGHT[0],
    WEIGHT[1],
    WEIGHT[2],
    LATERAL_CA[0],
    LATERAL_CA[1],
    DECENTRE_X,
    DECENTRE_Y,
];

/// The lateral colour rows: label, channel index (0 red, 1 blue) and tooltip.
const LATERAL: [(&str, usize, &str); 2] = [
    (
        "Red shift",
        0,
        "How far the red image lies from the green one at the corner, in percent of the distance from the centre to the corner (the half diagonal), positive outward: a lens reassembled with an element swapped or missing loses the correction of its lateral colour, and with red out a bright object fringes red on its side away from the axis; the camera's own figure shown dimmed",
    ),
    (
        "Blue shift",
        1,
        "How far the blue image lies from the green one at the corner, in percent of the half diagonal, positive outward; negative pulls blue in towards the axis, so a bright object fringes blue on its side towards the axis; the camera's own figure shown dimmed",
    ),
];

/// The decentring rows: label, axis index (0 across, 1 down), knob and tooltip.
const DECENTRE: [(&str, usize, &Dial, &str); 2] = [
    (
        "Decentre x",
        0,
        &DECENTRE_X,
        "The optical axis moved right of the frame's centre by an element seated off its axis, in percent of the half width; in the sensor's landscape orientation, so a portrait frame shows it turned: the fringes vanish at the axis and widen towards the far side, and the vignetting centres on it",
    ),
    (
        "Decentre y",
        1,
        &DECENTRE_Y,
        "The optical axis moved down from the frame's centre, in percent of the half height; in the sensor's landscape orientation, so a portrait frame shows it turned",
    ),
];

/// The weight rows: label, channel index and tooltip.
const WEIGHTS: [(&str, usize, &str); 3] = [
    (
        "Red weight",
        0,
        "Share of the scene's linear red in its infrared: most surfaces reflect infrared about as they reflect red",
    ),
    (
        "Green weight",
        1,
        "Share of the scene's linear green in its infrared",
    ),
    (
        "Blue weight",
        2,
        "Share of the scene's linear blue in its infrared: low, so a clear sky, blue by Rayleigh scattering, stays dark",
    ),
];

/// The lateral colour of a freshly reassembled lens, `[red, blue]` in fractions of the half diagonal.
///
/// An element swapped or seated back to front: red 0.4 % out and blue 0.3 % in at the
/// corner, past the 0.15 % lens tests call severe, about 6 and 4 photosites at the
/// A520's corner, so the fringes show at 1:1 and faintly at the previews' size.
pub const FRESH_LATERAL_CA_FRAC: [f64; 2] = [0.004, -0.003];

/// The optics bend's two switches and values.
///
/// The default holds the core's filter and estimate, the filter fully off the sensor and
/// the infrared from the weighted sum alone, and a lens with [`FRESH_LATERAL_CA_FRAC`]
/// on a centred axis, with the filter seated and the lens as the factory built it.
#[derive(Debug, Clone, PartialEq)]
pub struct OpticsPanel {
    /// Whether the filter is pulled.
    pub enabled: bool,
    /// Whether the lens is reassembled: its lateral colour and its axis are written.
    pub lens: bool,
    /// The values, the filter's kept while it is seated and the lens's while it is the factory's.
    pub bend: OpticsBend,
}

impl Default for OpticsPanel {
    fn default() -> Self {
        Self {
            enabled: false,
            lens: false,
            bend: OpticsBend {
                lateral_ca_frac: Some(FRESH_LATERAL_CA_FRAC),
                ..OpticsBend::default()
            },
        }
    }
}

impl OpticsPanel {
    /// The panel showing `preset`'s optics bend, or the default values with the filter seated.
    #[must_use]
    pub fn from_preset(preset: &Preset) -> Self {
        let mut panel = Self::default();
        panel.load(preset);
        panel
    }

    /// Sets the panel from `preset`; without an optics bend only the switches move.
    ///
    /// The lens is reassembled where the section sets a lateral colour or moves the
    /// axis; the filter is pulled where the section pulls it at all, or where it bends
    /// nothing else. The estimate of the infrared is the section's either way; the
    /// filter's position is kept while the filter is seated, the lens's values while
    /// the lens is the factory's.
    pub fn load(&mut self, preset: &Preset) {
        let Some(bend) = preset.bend.optics else {
            self.enabled = false;
            self.lens = false;
            return;
        };
        self.lens = lens_bent(&bend);
        self.enabled = bend.ir_cut_pulled_frac > 0.0 || !self.lens;
        self.bend.nir_weights = bend.nir_weights;
        self.bend.foliage_nir = bend.foliage_nir;
        self.bend.nir_scale = bend.nir_scale;
        if self.enabled {
            self.bend.ir_cut_pulled_frac = bend.ir_cut_pulled_frac;
        }
        if self.lens {
            self.bend.lateral_ca_frac = bend.lateral_ca_frac;
            self.bend.decentre_frac = bend.decentre_frac;
        }
    }

    /// The preset's `[bend.optics]` section; `None` while the filter is seated and the lens the factory's.
    ///
    /// With the filter seated the section holds it in place, `ir_cut_pulled_frac = 0`;
    /// with the factory's lens it holds no lateral colour and a centred axis.
    #[must_use]
    pub fn bend(&self) -> Option<OpticsBend> {
        if !self.enabled && !self.lens {
            return None;
        }
        let mut bend = self.bend;
        if !self.enabled {
            bend.ir_cut_pulled_frac = 0.0;
        }
        if !self.lens {
            bend.lateral_ca_frac = None;
            bend.decentre_frac = [0.0, 0.0];
        }
        Some(bend)
    }

    /// Writes the panel into `preset`.
    pub fn apply(&self, preset: &mut Preset) {
        preset.bend.optics = self.bend();
    }

    /// Draws the panel for `camera`, whose lens sets the softness of the filter's edge and the lateral colour.
    pub fn show(&mut self, ui: &mut Ui, bench: &mut Bench<'_>, camera: &Camera) -> Edit {
        let mut edit = Edit::default();
        edit.record(&panels::bend_header(
            ui,
            bench,
            Block::Filter,
            &mut self.enabled,
            "IR-cut filter",
            ["seated", "pulled"],
        ));
        ui.scope(|ui| {
            if !self.enabled {
                ui.multiply_opacity(panels::OFF_OPACITY);
            }
            let bend = &mut self.bend;
            let edge = camera.lens.filter_edge_blur_frac * 100.0;
            panels::grid(ui, "optics-filter", |ui| {
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Pulled",
                    "How far the hot mirror has slid off the sensor, from the top: 0 covers every row, 100 % none",
                    &mut bend.ir_cut_pulled_frac,
                    &bench.knob(&PULLED),
                );
                panels::hint_row(
                    ui,
                    &format!(
                        "Its shadow edge spans {} % of the height",
                        panels::significant(edge, 2)
                    ),
                );
            });

            panels::section(ui, "Scene infrared, estimated");
            panels::hint(
                ui,
                "A photo records no infrared, so it is guessed from each pixel's colour.",
            );
            panels::grid(ui, "optics-nir", |ui| {
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Level",
                    "Infrared radiance relative to visible for a scene of equal energy: a grey surface reflects this times the weights' sum of its visible level",
                    &mut bend.nir_scale,
                    &bench.knob(&LEVEL),
                );
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Foliage",
                    "Infrared of chlorophyll relative to its visible green, the Wood effect, on the assumption that green means foliage: 0 treats foliage as any surface, 4 is a typical leaf",
                    &mut bend.foliage_nir,
                    &bench.knob(&FOLIAGE),
                );
                panels::hint_row(
                    ui,
                    "An assumption: green means chlorophyll",
                );
                for (label, channel, hover) in WEIGHTS {
                    panels::knob_row(
                        ui,
                        &mut edit,
                        label,
                        hover,
                        &mut bend.nir_weights[channel],
                        &bench.knob(&WEIGHT[channel]),
                    );
                }
            });
            panels::hint(
                ui,
                &format!(
                    "Infrared of grey {:.2} ×, of pure blue {:.2} ×, relative to visible.",
                    grey_nir(bend),
                    bend.nir_scale * bend.nir_weights[2],
                ),
            );
        });
        edit |= self.show_lens(ui, bench, camera);
        edit
    }

    /// Draws the lens block: its switch, the lateral colour, the axis and the readout.
    fn show_lens(&mut self, ui: &mut Ui, bench: &mut Bench<'_>, camera: &Camera) -> Edit {
        let mut edit = Edit::default();
        edit.record(&panels::block_header(
            ui,
            bench,
            Block::Lens,
            &mut self.lens,
            "Lens",
            ["factory", "reassembled"],
        ));
        ui.scope(|ui| {
            if !self.lens {
                ui.multiply_opacity(panels::OFF_OPACITY);
            }
            let bend = &mut self.bend;
            let own = LATERAL_CA.map(|dial| bench.default(&dial));
            panels::grid(ui, "optics-lens", |ui| {
                for (label, channel, hover) in LATERAL {
                    let mut value = bend.lateral_ca_frac.unwrap_or(own)[channel];
                    let before = value;
                    panels::default_row(
                        ui,
                        &mut edit,
                        label,
                        hover,
                        &mut value,
                        own[channel],
                        &bench.knob(&LATERAL_CA[channel]),
                    );
                    if value.total_cmp(&before).is_ne() {
                        set_lateral(&mut bend.lateral_ca_frac, own, channel, value);
                    }
                }
                for (label, axis, dial, hover) in DECENTRE {
                    panels::knob_row(
                        ui,
                        &mut edit,
                        label,
                        hover,
                        &mut bend.decentre_frac[axis],
                        &bench.knob(dial),
                    );
                }
            });
            panels::hint(ui, &lens_readout(camera, bend));
        });
        edit
    }
}

/// Whether `bend` changes the lens: it sets a lateral colour or moves the optical axis.
#[must_use]
pub fn lens_bent(bend: &OpticsBend) -> bool {
    bend.lateral_ca_frac.is_some() || bend.decentre_frac.iter().any(|&frac| frac != 0.0)
}

/// Sets one channel of the lens's lateral colour, the other kept; the camera's own figure is `None`.
///
/// `own` is the camera's `[lens] lateral_ca_frac`. A pair equal to it is the camera's
/// lens and is stored as `None`, so a channel returned to the camera's figure while the
/// other is too leaves no override.
pub fn set_lateral(lateral: &mut Option<[f64; 2]>, own: [f64; 2], channel: usize, value: f64) {
    let mut pair = lateral.unwrap_or(own);
    pair[channel] = value;
    let differs = pair.iter().zip(own).any(|(a, b)| a.total_cmp(&b).is_ne());
    *lateral = differs.then_some(pair);
}

/// The shift of the red and blue images against green at the far corner, in native photosites.
///
/// The images are scaled by `1 + frac` about the optical axis, so a point moves `frac`
/// times its distance from the axis; the far corner lies `1 + |x|` half widths and `1 +
/// |y|` half heights from an axis decentred by `[x, y]`.
#[must_use]
pub fn corner_shift_px(camera: &Camera, bend: &OpticsBend) -> [f64; 2] {
    let frac = bend.lateral_ca_frac.unwrap_or(camera.lens.lateral_ca_frac);
    let half_width = 0.5 * f64::from(camera.sensor.native_width);
    let half_height = 0.5 * f64::from(camera.sensor.native_height);
    let reach = math::hypot(
        half_width * (1.0 + bend.decentre_frac[0].abs()),
        half_height * (1.0 + bend.decentre_frac[1].abs()),
    );
    frac.map(|frac| frac * reach)
}

/// The readout under the lens's knobs: how far red and blue land from green at the far corner.
#[must_use]
pub fn lens_readout(camera: &Camera, bend: &OpticsBend) -> String {
    let sensor = &camera.sensor;
    let [red, blue] = corner_shift_px(camera, bend);
    if red == 0.0 && blue == 0.0 {
        return "Red, green and blue meet: no lateral colour.".to_owned();
    }
    let place = |shift: f64| {
        if shift == 0.0 {
            "on green".to_owned()
        } else {
            format!(
                "{} px {}",
                panels::significant(shift.abs(), 2),
                if shift > 0.0 { "out" } else { "in" }
            )
        }
    };
    let corner = if bend.decentre_frac.iter().any(|&frac| frac != 0.0) {
        "far corner"
    } else {
        "corners"
    };
    format!(
        "At the {corner}, red {} and blue {} of green, on the {} × {} sensor.",
        place(red),
        place(blue),
        sensor.native_width,
        sensor.native_height,
    )
}

/// The estimated infrared of a grey surface relative to its visible level.
///
/// `nir_scale` times the sum of the weights; the foliage term is zero on grey.
#[must_use]
pub fn grey_nir(bend: &OpticsBend) -> f64 {
    bend.nir_scale * bend.nir_weights.iter().sum::<f64>()
}
