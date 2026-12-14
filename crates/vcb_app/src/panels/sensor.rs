//! The sensor panel: the exposure time and whether the readout smears.
//!
//! The exposure time is the preset's `[sensor] exposure_s`. It starts dimmed at the
//! camera's own value; moving the knob writes the override and its reset button
//! removes it again (and the section with it). The collected light scales with the
//! exposure over the camera's nominal exposure, so a longer time brightens the frame
//! until the well or the converter clips, unless auto-exposure compensates within its
//! two stops; dark charge and hot photosites grow with it too. A new exposure reaches
//! the running camera without a power cycle.
//!
//! The knob sets the still exposure. In movie mode the panel shows, read-only, what the
//! electronic shutter integrates: the preset's or the camera's movie exposure, at most
//! one frame period. The smear flag belongs to the readout mode's shutter and is shown
//! read-only too: the mechanical shutter of the still readout closes during the
//! transfer, the electronic shutter of the movie readout leaves the array lit.
//!
//! Below, the "Sensor bend" block sets the preset's `[bend.sensor]` section with its
//! own power switch: the sensor's temperature in degrees Celsius and its substrate
//! bias in volts, each dimmed at the camera's value (`reference_temp_c`, the nominal
//! `substrate_v`) until moved, with a reset back to it. A readout shows the dark
//! current at the set temperature as a multiple of the camera's, `2^((T - T_ref) /
//! dark_doubling_c)`, and the full well at the set bias, with the overflow drain's
//! remaining capacity below nominal. [`SensorBendPanel`] keeps both values while the
//! sensor is stock.
//!
//! The "Damaged array" block, with its own switch, the array intact or damaged, writes
//! the defects into the same section: blocked, leaking and trapping vertical registers
//! (dead, hot and trap columns) and clusters of dead and hot photosites, each a density
//! per megapixel of the native sensor on a logarithmic knob, and the traps' capacity in
//! electrons, dimmed at the core's default until moved. A readout counts the defects the
//! densities place on this unit's native sensor, hashed from its `unit_seed`. The two
//! switches share the section, each writing only its own fields, and the panel keeps
//! the defects while the array is intact.
//!
//! Last, the "Light leak" block sets the preset's `[bend.leak]` section with its own
//! power switch, the body sealed or open: light entering behind the lens from one edge
//! of the sensor, past the aperture, the shutter and the IR-cut filter. The edge is a
//! choice of the four in the sensor's landscape orientation; the radiance at the
//! opening is in multiples of reference white's, the spread over which the glow falls
//! by `1/e` a percentage of the frame across the edge, the colour three multiples of
//! white's red, green and blue in linear sRGB, and the near infrared a multiple of
//! daylight's share. A readout shows the glow's `1/e` distance in the sensor's columns
//! or rows and what of it reaches the far edge, `e^(-1 / spread_frac)`. [`LeakPanel`]
//! keeps the values while the body is sealed.

use eframe::egui::Ui;
use vcb_core::preset::{Edge, LeakBend, Mode, SensorBend, SensorOverride};
use vcb_core::sensor::{ColumnKind, SiteKind};
use vcb_core::{Camera, Preset, Timing, math};

use crate::panels::{self, Bench, Block, Dial, Edit, Scale};
use crate::theme;

/// The exposure knob: logarithmic, stored in seconds, shown in milliseconds.
pub const EXPOSURE: Dial = Dial::new("sensor.exposure_s").shown(Scale::Times(1e3), " ms");

/// The temperature knob: freeze spray to a heat gun, in whole degrees.
pub const TEMPERATURE: Dial = Dial::new("bend.sensor.temperature_c").decimals(0);

/// The substrate-bias knob: either way of the camera's nominal bias, to a hundredth of a volt.
pub const BIAS: Dial = Dial::new("bend.sensor.substrate_v").decimals(2);

/// The temperature of a fresh sensor bend: a heat gun on the sensor, in degrees Celsius.
pub const DEFAULT_TEMPERATURE_C: f64 = 70.0;

/// The defect density knobs, per megapixel of the native sensor: none, then logarithmic.
///
/// On the A520's 3.9 MP a density of 1 places about four defects of its kind, and 100
/// every sixth column.
const fn density(key: &'static str) -> Dial {
    Dial::new(key).unit(" per MP").zero_reads("none")
}

/// The trap capacity knob: electrons, logarithmic, dimmed at the core's default.
///
/// From a trap that only a deep shadow feels to the core's limit, eight of the A520's
/// full wells; the core's default is 4 % of reference white's charge at the nominal
/// exposure on the A520.
pub const TRAP_CAPACITY: Dial = Dial::new("bend.sensor.trap_capacity_e");

/// The densities of a fresh damaged array, per megapixel of the native sensor.
///
/// A few of each kind: on the A520's 3.9 MP, on average four dead and two hot columns,
/// four traps and eight clusters of each kind, enough to find on a daylight frame.
const FRESH_DAMAGE: SensorBend = SensorBend {
    temperature_c: None,
    substrate_v: None,
    dead_columns_per_mpix: 1.0,
    hot_columns_per_mpix: 0.5,
    trap_columns_per_mpix: 1.0,
    trap_capacity_e: None,
    dead_clusters_per_mpix: 2.0,
    hot_clusters_per_mpix: 2.0,
};

/// The rows of the defect densities: label, field and tooltip.
const DEFECTS: [(&str, Density, &str); 5] = [
    (
        "Dead columns",
        Density::DeadColumns,
        "Vertical registers blocked or shorted to the substrate, by static or a fall, per megapixel of the native sensor: no charge from beyond the defect reaches the readout, so the column is dark from the defect to the edge away from the register, whatever the light; sensor columns run across a portrait frame",
    ),
    (
        "Hot columns",
        Density::HotColumns,
        "Leaking sites in the vertical registers, per megapixel of the native sensor: each adds a dark charge to every packet that crosses it, so the column is bright from the defect to the far edge, and brighter with the heat",
    ),
    (
        "Trap columns",
        Density::TrapColumns,
        "Charge traps in the vertical registers, per megapixel of the native sensor: each takes up to its capacity from every packet and gives it back slowly, so beyond it the column darkens where the charge is low and trails behind bright runs; bright ground hides it",
    ),
    (
        "Dead clusters",
        Density::DeadClusters,
        "Clusters of a few adjacent photosites that collect nothing, per megapixel of the native sensor: dark specks, coloured by the demosaic",
    ),
    (
        "Hot clusters",
        Density::HotClusters,
        "Clusters of a few adjacent photosites with a strong dark current, per megapixel of the native sensor: grey to white specks that grow with the exposure and the heat and bloom past the well",
    ),
];

/// The tooltip of the trap capacity.
const TRAP_CAPACITY_HOVER: &str = "Electrons a trap takes from each packet, the unit's traps spread from half to twice it: a packet below it loses most of its charge there, one far above it hardly shows; the core's default shown dimmed, 4 % of reference white's charge on the A520";

/// A defect density of `[bend.sensor]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Density {
    /// `dead_columns_per_mpix`.
    DeadColumns,
    /// `hot_columns_per_mpix`.
    HotColumns,
    /// `trap_columns_per_mpix`.
    TrapColumns,
    /// `dead_clusters_per_mpix`.
    DeadClusters,
    /// `hot_clusters_per_mpix`.
    HotClusters,
}

impl Density {
    /// The density's knob.
    #[must_use]
    const fn dial(self) -> Dial {
        match self {
            Self::DeadColumns => density("bend.sensor.dead_columns_per_mpix"),
            Self::HotColumns => density("bend.sensor.hot_columns_per_mpix"),
            Self::TrapColumns => density("bend.sensor.trap_columns_per_mpix"),
            Self::DeadClusters => density("bend.sensor.dead_clusters_per_mpix"),
            Self::HotClusters => density("bend.sensor.hot_clusters_per_mpix"),
        }
    }

    /// The section's field of the density.
    fn slot(self, bend: &mut SensorBend) -> &mut f64 {
        match self {
            Self::DeadColumns => &mut bend.dead_columns_per_mpix,
            Self::HotColumns => &mut bend.hot_columns_per_mpix,
            Self::TrapColumns => &mut bend.trap_columns_per_mpix,
            Self::DeadClusters => &mut bend.dead_clusters_per_mpix,
            Self::HotClusters => &mut bend.hot_clusters_per_mpix,
        }
    }
}

/// The leak's radiance knob: multiples of reference white, logarithmic.
pub const RADIANCE: Dial = Dial::new("bend.leak.radiance");

/// The spread knob of a leak from the left or right: percent of the frame's width, logarithmic.
pub const SPREAD_WIDTH: Dial =
    Dial::new("bend.leak.spread_frac").shown(Scale::Times(100.0), " % of width");

/// The spread knob of a leak from the top or bottom: percent of the frame's height, logarithmic.
pub const SPREAD_HEIGHT: Dial =
    Dial::new("bend.leak.spread_frac").shown(Scale::Times(100.0), " % of height");

/// The knobs of the leak's colour channels, red, green and blue: multiples of white's, linear.
pub const COLOUR: [Dial; 3] = [
    Dial::new("bend.leak.colour[0]").decimals(2),
    Dial::new("bend.leak.colour[1]").decimals(2),
    Dial::new("bend.leak.colour[2]").decimals(2),
];

/// The leak's near-infrared knob: multiples of daylight's share, linear.
pub const NIR: Dial = Dial::new("bend.leak.nir").decimals(2);

/// Every knob of the sensor panel and its three blocks.
pub const DIALS: [Dial; 16] = [
    EXPOSURE,
    TEMPERATURE,
    BIAS,
    Density::DeadColumns.dial(),
    Density::HotColumns.dial(),
    Density::TrapColumns.dial(),
    Density::DeadClusters.dial(),
    Density::HotClusters.dial(),
    TRAP_CAPACITY,
    RADIANCE,
    SPREAD_WIDTH,
    SPREAD_HEIGHT,
    COLOUR[0],
    COLOUR[1],
    COLOUR[2],
    NIR,
];

/// The edge choices in panel order, each read as the preset writes it.
pub const EDGES: [(Edge, &str); 4] = [
    (Edge::Left, "left"),
    (Edge::Right, "right"),
    (Edge::Top, "top"),
    (Edge::Bottom, "bottom"),
];

/// Width of the edge choice, in points.
const EDGE_WIDTH: f32 = theme::GRID * 9.0;

/// The tooltip of the leak's edge.
const EDGE_HOVER: &str = "The side of the sensor the light gets in from, through a drilled hole, an opened seam or a loose lens mount; in the sensor's landscape orientation, so a portrait frame shows the leak turned with the picture";

/// The colour channels in panel order: the label, the index into `colour` and the tooltip.
const CHANNELS: [(&str, usize, &str); 3] = [
    (
        "Red",
        0,
        "The leak's red in linear sRGB relative to white's, 1 for daylight; light through red plastic keeps its red",
    ),
    (
        "Green",
        1,
        "The leak's green in linear sRGB relative to white's, 1 for daylight; red plastic passes little of it",
    ),
    (
        "Blue",
        2,
        "The leak's blue in linear sRGB relative to white's, 1 for daylight; red plastic passes almost none",
    ),
];

/// The preset's exposure override, if it sets one.
#[must_use]
pub fn exposure_override(preset: &Preset) -> Option<f64> {
    preset.sensor.and_then(|sensor| sensor.exposure_s)
}

/// Sets the preset's exposure override, or removes it with `None`.
///
/// Removing the last value of the `[sensor]` section removes the section.
pub fn set_exposure(sensor: &mut Option<SensorOverride>, exposure_s: Option<f64>) {
    if exposure_s.is_some() {
        sensor
            .get_or_insert_with(SensorOverride::default)
            .exposure_s = exposure_s;
    } else if let Some(section) = sensor.as_mut() {
        section.exposure_s = None;
        if *section == SensorOverride::default() {
            *sensor = None;
        }
    }
}

/// The time the sensor integrates in `mode`, as the simulator resolves it, in seconds.
///
/// Still: the preset's exposure, else the camera's still exposure. Movie: the preset's
/// exposure, else the camera's movie exposure, at most one frame period.
#[must_use]
pub fn integration_s(camera: &Camera, preset: &Preset, mode: Mode) -> f64 {
    let set = exposure_override(preset);
    match mode {
        Mode::Still => set.unwrap_or(camera.still.exposure_s),
        Mode::Movie => set
            .unwrap_or(camera.movie.exposure_s)
            .min(1.0 / camera.movie.fps),
    }
}

/// Draws the sensor controls for `preset` on `camera`.
pub fn show(ui: &mut Ui, bench: &mut Bench<'_>, preset: &mut Preset, camera: &Camera) -> Edit {
    let mut edit = Edit::default();
    panels::header(ui, "Sensor", None);
    let mode = preset.readout.mode;
    panels::grid(ui, "sensor", |ui| {
        match mode {
            Mode::Still => {
                let mut exposure = exposure_override(preset);
                let before = exposure;
                panels::override_row(
                    ui,
                    &mut edit,
                    "Exposure",
                    "Integration time: the light collected, the dark charge and the hot photosites grow with it",
                    &mut exposure,
                    bench.default(&EXPOSURE),
                    &bench.knob(&EXPOSURE),
                );
                if exposure != before {
                    set_exposure(&mut preset.sensor, exposure);
                }
            }
            Mode::Movie => {
                let frame_s = 1.0 / camera.movie.fps;
                let source = if exposure_override(preset).is_some() {
                    "from the preset"
                } else {
                    "the camera's"
                };
                panels::value_row(
                    ui,
                    "Exposure",
                    &format!(
                        "{:.2} ms, {source}",
                        integration_s(camera, preset, Mode::Movie) * 1e3
                    ),
                    &format!(
                        "The electronic shutter integrates at most one frame, {:.1} ms at {} fps; set the exposure in still mode",
                        frame_s * 1e3,
                        camera.movie.fps
                    ),
                );
            }
        }
        let (smear, shutter) = match mode {
            Mode::Still => (camera.still.smear, "mechanical shutter"),
            Mode::Movie => (camera.movie.smear, "electronic shutter"),
        };
        panels::value_row(
            ui,
            "Smear",
            &format!("{}, {shutter}", if smear { "on" } else { "off" }),
            "Whether light reaches the vertical register during the transfer; set by the readout mode",
        );
    });
    let nominal = camera.sensor.nominal_exposure_s;
    let exposure = integration_s(camera, preset, mode);
    panels::hint(
        ui,
        &format!(
            "{:+.2} stops of light against the nominal {:.2} ms; auto-exposure may take back up to two.",
            math::log2(exposure / nominal),
            nominal * 1e3
        ),
    );
    edit
}

/// The sensor bend's two switches and values: the heat and bias, and the damaged array.
#[derive(Debug, Clone, PartialEq)]
pub struct SensorBendPanel {
    /// Whether the sensor is bent: its temperature and substrate bias are written.
    pub enabled: bool,
    /// Whether the array is damaged: the defect densities and the trap capacity are written.
    pub damaged: bool,
    /// The values, the heat's kept while the sensor is stock and the defects' while the
    /// array is intact; `None` is the camera's own.
    pub bend: SensorBend,
}

impl Default for SensorBendPanel {
    /// A heat gun at 70 °C on the sensor, the bias at the camera's, a few defects, stock and intact.
    fn default() -> Self {
        Self {
            enabled: false,
            damaged: false,
            bend: SensorBend {
                temperature_c: Some(DEFAULT_TEMPERATURE_C),
                substrate_v: None,
                ..FRESH_DAMAGE
            },
        }
    }
}

impl SensorBendPanel {
    /// The panel showing `preset`'s sensor bend, or the default values, stock.
    #[must_use]
    pub fn from_preset(preset: &Preset) -> Self {
        let mut panel = Self::default();
        panel.load(preset);
        panel
    }

    /// Sets the panel from `preset`; without a sensor bend only the switches move.
    ///
    /// The array is damaged where the section sets a defect density or the trap
    /// capacity; the sensor is bent where it sets a temperature or a bias, or where it
    /// sets nothing at all. Each block's values are kept while its switch is off.
    pub fn load(&mut self, preset: &Preset) {
        let Some(bend) = preset.bend.sensor else {
            self.enabled = false;
            self.damaged = false;
            return;
        };
        self.damaged = is_damaged(&bend);
        self.enabled = bend.temperature_c.is_some() || bend.substrate_v.is_some() || !self.damaged;
        if self.damaged {
            self.bend = SensorBend {
                temperature_c: self.bend.temperature_c,
                substrate_v: self.bend.substrate_v,
                ..bend
            };
        }
        if self.enabled {
            self.bend.temperature_c = bend.temperature_c;
            self.bend.substrate_v = bend.substrate_v;
        }
    }

    /// The preset's `[bend.sensor]` section; `None` while the sensor is stock and the array intact.
    ///
    /// A stock sensor writes the camera's temperature and bias, an intact array no defect.
    #[must_use]
    pub fn bend(&self) -> Option<SensorBend> {
        if !self.enabled && !self.damaged {
            return None;
        }
        let mut bend = if self.damaged {
            self.bend
        } else {
            SensorBend {
                temperature_c: self.bend.temperature_c,
                substrate_v: self.bend.substrate_v,
                ..SensorBend::default()
            }
        };
        if !self.enabled {
            bend.temperature_c = None;
            bend.substrate_v = None;
        }
        Some(bend)
    }

    /// Writes the panel into `preset`.
    pub fn apply(&self, preset: &mut Preset) {
        preset.bend.sensor = self.bend();
    }

    /// Draws the block for `camera`, whose `[sensor]` section holds the reference values.
    pub fn show(&mut self, ui: &mut Ui, bench: &mut Bench<'_>, camera: &Camera) -> Edit {
        let mut edit = Edit::default();
        edit.record(&panels::block_header(
            ui,
            bench,
            Block::SensorBend,
            &mut self.enabled,
            "Sensor",
            ["stock", "bent"],
        ));
        let sensor = &camera.sensor;
        ui.scope(|ui| {
            if !self.enabled {
                ui.multiply_opacity(panels::OFF_OPACITY);
            }
            let bend = &mut self.bend;
            panels::grid(ui, "sensor-bend", |ui| {
                panels::override_row(
                    ui,
                    &mut edit,
                    "Temperature",
                    &format!(
                        "The sensor under a heat gun or freeze spray: its dark current doubles every {} °C, and with it the grain, the hot photosites and the output amplifier's glow in the readout's first corner, while the read noise rises; the camera's {} °C shown dimmed",
                        panels::significant(sensor.dark_doubling_c, 2),
                        panels::significant(sensor.reference_temp_c, 2),
                    ),
                    &mut bend.temperature_c,
                    bench.default(&TEMPERATURE),
                    &bench.knob(&TEMPERATURE),
                );
                panels::override_row(
                    ui,
                    &mut edit,
                    "Substrate bias",
                    &format!(
                        "A pot on VSUB, which sets the overflow drain's barrier: above the camera's {:.1} V the well shrinks and highlights clip while the drain takes the excess; below it the well deepens but the drain takes less, none {} V below, so highlights bloom along the columns, and in movie mode the electronic shutter clears less and smears more",
                        sensor.substrate_v,
                        panels::significant(sensor.drain_loss_v, 2),
                    ),
                    &mut bend.substrate_v,
                    bench.default(&BIAS),
                    &bench.knob(&BIAS),
                );
            });
            panels::hint(ui, &bend_readout(camera, bend));
        });
        edit |= self.show_damage(ui, bench, camera);
        edit
    }

    /// Draws the damaged array's block: its switch, the densities, the trap capacity and the count.
    fn show_damage(&mut self, ui: &mut Ui, bench: &mut Bench<'_>, camera: &Camera) -> Edit {
        let mut edit = Edit::default();
        edit.record(&panels::block_header(
            ui,
            bench,
            Block::Damage,
            &mut self.damaged,
            "Array",
            ["intact", "damaged"],
        ));
        ui.scope(|ui| {
            if !self.damaged {
                ui.multiply_opacity(panels::OFF_OPACITY);
            }
            let bend = &mut self.bend;
            panels::grid(ui, "sensor-damage", |ui| {
                for (label, density, hover) in DEFECTS {
                    let knob = bench.knob(&density.dial());
                    panels::knob_row(ui, &mut edit, label, hover, density.slot(bend), &knob);
                    if density == Density::TrapColumns {
                        panels::override_row(
                            ui,
                            &mut edit,
                            "Trap capacity",
                            TRAP_CAPACITY_HOVER,
                            &mut bend.trap_capacity_e,
                            bench.default(&TRAP_CAPACITY),
                            &bench.knob(&TRAP_CAPACITY),
                        );
                    }
                }
            });
            panels::hint(ui, &damage_readout(camera, bend));
        });
        edit
    }
}

/// Whether `bend` damages the array: a defect density above zero or a trap capacity set.
#[must_use]
pub fn is_damaged(bend: &SensorBend) -> bool {
    bend.has_defects() || bend.trap_capacity_e.is_some()
}

/// The defects `bend`'s densities place on the camera's native sensor, counted by kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DefectCount {
    /// Blocked vertical registers.
    pub dead_columns: usize,
    /// Leaking register sites.
    pub hot_columns: usize,
    /// Charge traps.
    pub trap_columns: usize,
    /// Photosites of the dead clusters.
    pub dead_sites: usize,
    /// Photosites of the hot clusters.
    pub hot_sites: usize,
}

/// Counts the defects of `bend` on the camera's native still sensor, as the simulator places them.
///
/// The sites, kinds and strengths are hashed from the camera's `unit_seed`, so the
/// count is this unit's. `None` if the camera does not accept the section.
#[must_use]
pub fn defect_count(camera: &Camera, bend: &SensorBend) -> Option<DefectCount> {
    let mut preset = Preset::new(camera.info.name.clone());
    preset.bend.sensor = Some(SensorBend {
        temperature_c: None,
        substrate_v: None,
        ..*bend
    });
    let sensor = &camera.sensor;
    let timing = Timing::derive(camera, &preset, sensor.native_width, sensor.native_height).ok()?;
    let params = vcb_core::sensor::Params::resolve(camera, &preset, &timing).ok()?;
    let mut count = DefectCount::default();
    let Some(defects) = params.defects else {
        return Some(count);
    };
    for column in defects.columns() {
        match column.kind {
            ColumnKind::Blocked => count.dead_columns += 1,
            ColumnKind::Leaking { .. } => count.hot_columns += 1,
            ColumnKind::Trap { .. } => count.trap_columns += 1,
        }
    }
    for site in defects.sites() {
        match site.kind {
            SiteKind::Dead => count.dead_sites += 1,
            SiteKind::Hot { .. } => count.hot_sites += 1,
        }
    }
    Some(count)
}

/// The readout under the damaged array's knobs: the defects on this unit's native sensor.
#[must_use]
pub fn damage_readout(camera: &Camera, bend: &SensorBend) -> String {
    let sensor = &camera.sensor;
    let Some(count) = defect_count(camera, bend) else {
        return String::new();
    };
    if count == DefectCount::default() {
        return "No defect on this unit's sensor.".to_owned();
    }
    format!(
        "On this unit's {} × {} sensor: {} dead, {} hot and {} trap columns; {} dead and {} hot photosites in clusters.",
        sensor.native_width,
        sensor.native_height,
        count.dead_columns,
        count.hot_columns,
        count.trap_columns,
        count.dead_sites,
        count.hot_sites,
    )
}

/// The dark current at `bend`'s temperature as a multiple of the camera's at its reference.
///
/// `2^((T - T_ref) / dark_doubling_c)`, `T` the bend's temperature or the camera's
/// `reference_temp_c`, `T_ref`; exactly 1 at the reference.
#[must_use]
pub fn dark_multiple(camera: &Camera, bend: &SensorBend) -> f64 {
    let sensor = &camera.sensor;
    let temperature_c = bend.temperature_c.unwrap_or(sensor.reference_temp_c);
    math::exp2((temperature_c - sensor.reference_temp_c) / sensor.dark_doubling_c)
}

/// The full well and the overflow drain's share of its capacity at `bend`'s substrate bias.
///
/// As the simulator resolves them ([`vcb_core::sensor::Params`]): the well in
/// electrons, and the drain's capacity relative to the nominal bias's, 1 at nominal
/// and above. `None` if the bend's values lie outside what the camera accepts.
#[must_use]
pub fn well_at_bias(camera: &Camera, bend: &SensorBend) -> Option<(f64, f64)> {
    let mut preset = Preset::new(camera.info.name.clone());
    preset.bend.sensor = Some(*bend);
    let sensor = &camera.sensor;
    let timing = Timing::derive(camera, &preset, sensor.native_width, sensor.native_height).ok()?;
    let params = vcb_core::sensor::Params::resolve(camera, &preset, &timing).ok()?;
    Some((f64::from(params.well_e()), f64::from(params.drain_ratio)))
}

/// The readout under the sensor bend's knobs: the dark current's multiple and the full well.
///
/// The overflow drain's remaining capacity joins it while the bias lies below nominal.
#[must_use]
pub fn bend_readout(camera: &Camera, bend: &SensorBend) -> String {
    let dark = format!(
        "Dark current {} × that at {} °C",
        panels::significant(dark_multiple(camera, bend), 3),
        panels::significant(camera.sensor.reference_temp_c, 2),
    );
    match well_at_bias(camera, bend) {
        Some((well_e, drain)) if drain < 1.0 => format!(
            "{dark}; full well {well_e:.0} e, overflow drain at {:.0} %.",
            drain * 100.0
        ),
        Some((well_e, _)) => format!("{dark}; full well {well_e:.0} e."),
        None => format!("{dark}."),
    }
}

/// The light leak's switch and values, a block at the end of the sensor panel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeakPanel {
    /// Whether the body is open: the section is written.
    pub enabled: bool,
    /// The values, kept while the body is sealed.
    pub bend: LeakBend,
}

impl LeakPanel {
    /// The panel showing `preset`'s light leak, or the default values, sealed.
    #[must_use]
    pub fn from_preset(preset: &Preset) -> Self {
        let mut panel = Self::default();
        panel.load(preset);
        panel
    }

    /// Sets the panel from `preset`; without a light leak only the switch moves.
    pub fn load(&mut self, preset: &Preset) {
        match preset.bend.leak {
            Some(bend) => {
                self.enabled = true;
                self.bend = bend;
            }
            None => self.enabled = false,
        }
    }

    /// The preset's `[bend.leak]` section; `None` while the body is sealed.
    #[must_use]
    pub fn bend(&self) -> Option<LeakBend> {
        self.enabled.then_some(self.bend)
    }

    /// Writes the panel into `preset`.
    pub fn apply(&self, preset: &mut Preset) {
        preset.bend.leak = self.bend();
    }

    /// Draws the block for `camera`, whose sensor's columns and rows the readout counts.
    pub fn show(&mut self, ui: &mut Ui, bench: &mut Bench<'_>, camera: &Camera) -> Edit {
        let mut edit = Edit::default();
        edit.record(&panels::block_header(
            ui,
            bench,
            Block::Leak,
            &mut self.enabled,
            "Body",
            ["sealed", "open"],
        ));
        ui.scope(|ui| {
            if !self.enabled {
                ui.multiply_opacity(panels::OFF_OPACITY);
            }
            let bend = &mut self.bend;
            panels::grid(ui, "sensor-leak", |ui| {
                panels::row_label(ui, "Edge").on_hover_text(EDGE_HOVER);
                edit.record(
                    &panels::dropdown(ui, "sensor-leak-edge", &mut bend.edge, &EDGES, EDGE_WIDTH)
                        .on_hover_text(EDGE_HOVER),
                );
                ui.label("");
                ui.end_row();
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Radiance",
                    "Brightness of the leak where it enters, in multiples of reference white's radiance: it comes in behind the aperture, so it is not stopped down with the scene, and auto-exposure metering through the sensor darkens the scene to make room for it",
                    &mut bend.radiance,
                    &bench.knob(&RADIANCE),
                );
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Spread",
                    "How far into the frame the glow falls to 1/e of its brightness at the opening, as a share of the frame across the leak: a soft glow scattered by the cavity, tight from a small hole, a veil from a wide seam",
                    &mut bend.spread_frac,
                    &bench.knob(spread_dial(bend.edge)),
                );
                for (label, channel, hover) in CHANNELS {
                    panels::knob_row(
                        ui,
                        &mut edit,
                        label,
                        hover,
                        &mut bend.colour[channel],
                        &bench.knob(&COLOUR[channel]),
                    );
                }
                panels::knob_row(
                    ui,
                    &mut edit,
                    "Near infrared",
                    "The leak's near infrared against its visible light, 1 for daylight: it enters behind the IR-cut filter, so the sensor takes all of it, and a daylight leak develops pink under the daylight balance, as a full-spectrum camera does; 0 for a light without infrared",
                    &mut bend.nir,
                    &bench.knob(&NIR),
                );
            });
            panels::hint(ui, &leak_readout(camera, bend));
        });
        edit
    }
}

/// The spread knob for a leak from `edge`: in percent of the frame's width or height.
#[must_use]
pub fn spread_dial(edge: Edge) -> &'static Dial {
    match edge {
        Edge::Left | Edge::Right => &SPREAD_WIDTH,
        Edge::Top | Edge::Bottom => &SPREAD_HEIGHT,
    }
}

/// The edge across the sensor from `edge`.
#[must_use]
pub fn opposite(edge: Edge) -> Edge {
    match edge {
        Edge::Left => Edge::Right,
        Edge::Right => Edge::Left,
        Edge::Top => Edge::Bottom,
        Edge::Bottom => Edge::Top,
    }
}

/// The share of the leak's brightness at the opening left at the far edge, `e^(-1 / spread_frac)`.
#[must_use]
pub fn far_edge_share(bend: &LeakBend) -> f64 {
    math::exp(-1.0 / bend.spread_frac)
}

/// The readout under the leak's knobs: the brightness at the opening, the glow's reach, the far edge.
///
/// The `1/e` distance is counted in the sensor's columns for a leak from the left or
/// right and in its rows for one from the top or bottom.
#[must_use]
pub fn leak_readout(camera: &Camera, bend: &LeakBend) -> String {
    if bend.radiance <= 0.0 {
        return "No light gets in.".to_owned();
    }
    let sensor = &camera.sensor;
    let (extent, lines) = match bend.edge {
        Edge::Left | Edge::Right => (sensor.native_width, "columns"),
        Edge::Top | Edge::Bottom => (sensor.native_height, "rows"),
    };
    let reach = if bend.spread_frac >= 1.0 {
        format!("1/e beyond the sensor's {extent} {lines}")
    } else {
        format!(
            "1/e after {:.0} of the sensor's {extent} {lines}",
            bend.spread_frac * f64::from(extent)
        )
    };
    format!(
        "{} × white at the {} edge, {reach}, {} % at the {} edge.",
        panels::significant(bend.radiance, 3),
        bend.edge,
        panels::significant(far_edge_share(bend) * 100.0, 3),
        opposite(bend.edge),
    )
}
