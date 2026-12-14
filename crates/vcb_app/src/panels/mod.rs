//! The inspector's panels, one per stage of the signal chain, and their shared widgets.
//!
//! The panels follow the signal: [`scene`], [`optics`], [`sensor`], [`readout`],
//! [`clocks`], [`afe`], [`bus`], the master clock ([`reclock`]), [`isp`] (the processor
//! and its JPEG encoder), the frame [`memory`], and the supply [`rail`] last, with the
//! [`strip`] above them as a map, and the bender's hands during a video ([`drift`]) at
//! the end, apart from the stages. Each panel edits the preset and reports an [`Edit`]:
//! whether a value changed, whether a control is being dragged, and whether a drag
//! just ended. The app turns those into preview and full renders.
//!
//! Panels of bends ([`optics`], [`clocks`], [`afe`], [`bus`], [`reclock`], [`memory`],
//! [`rail`]) and the bend blocks inside the optics, sensor and AFE panels (the lens, the
//! sensor bend, the damaged array and the light leak, the reset gate and the serial
//! link) hold their switch positions and values even while the bend is switched off, which the preset cannot store, and write
//! their section of the preset with `apply`; [`Panels`] holds the eleven, and the
//! [`readout`] panel's long edge, which it keeps while the resolution is native, where
//! the preset cannot hold one. The other panels, and the readout panel's other
//! controls, edit the preset directly.
//! Every control shows a physical value with its unit; [`Knob`] describes how a stored
//! value is shown. The knobs of the bends and the processor are made from the camera's
//! range table in the core, the one the roller draws from: a [`Dial`] names a field's
//! key and how the panel shows it, and the [`Bench`] of a pass makes its knob from the
//! table's bounds, scale, default and unit; the drift panel's knobs read the table's
//! ranges of the `[drift]` section. Every bend [`Block`], and the drift panel, has a die
//! and a reset beside its name; a click is left on the bench as an [`Ask`] for the app
//! to carry out.

pub mod afe;
pub mod bus;
pub mod clocks;
pub mod drift;
pub mod isp;
pub mod memory;
pub mod optics;
pub mod rail;
pub mod readout;
pub mod reclock;
pub mod scene;
pub mod sensor;
pub mod strip;

use std::borrow::Cow;
use std::ops::{BitOrAssign, RangeInclusive};

use eframe::egui::{
    self, Align, Align2, Button, Color32, ComboBox, CornerRadius, Layout, Response, RichText,
    Sense, Slider, SliderClamping, Stroke, StrokeKind, TextStyle, Ui, WidgetInfo,
};
use vcb_core::random::{self, Band, Number, Ranges, Section};
use vcb_core::{Preset, math};

use crate::theme;

/// Width of the label column of every panel, in points, so the controls line up.
pub const LABEL_WIDTH: f32 = theme::GRID * 14.0;

/// Width of the sliders in the panels, in points.
pub const SLIDER_WIDTH: f32 = theme::GRID * 17.0;

/// Smallest width of a slider's numeric field, in points, so most fields line up.
const VALUE_WIDTH: f32 = theme::GRID * 10.0;

/// Opacity of a control that shows the camera's own value.
const DEFAULT_OPACITY: f32 = 0.5;

/// Opacity of the controls of a bend that is switched off.
pub const OFF_OPACITY: f32 = 0.45;

/// What the user did to a panel during one UI pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one UI pass, any combination of which can be true"
)]
pub struct Edit {
    /// A value changed.
    pub changed: bool,
    /// A control is being dragged.
    pub dragging: bool,
    /// A drag ended.
    pub released: bool,
    /// The user asked to power-cycle the camera.
    pub power_cycle: bool,
}

impl Edit {
    /// Records what a widget's response reports.
    pub fn record(&mut self, response: &Response) {
        self.changed |= response.changed();
        self.dragging |= response.dragged();
        self.released |= response.drag_stopped();
    }
}

impl BitOrAssign for Edit {
    fn bitor_assign(&mut self, rhs: Self) {
        self.changed |= rhs.changed;
        self.dragging |= rhs.dragging;
        self.released |= rhs.released;
        self.power_cycle |= rhs.power_cycle;
    }
}

/// The inspector's panels, the strip's stages point at them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelId {
    /// Scene input.
    Scene,
    /// The IR-cut filter and the lens, `[bend.optics]`.
    Optics,
    /// Sensor.
    Sensor,
    /// Readout mode and resolution.
    Readout,
    /// The CCD transfer clock bend, `[bend.clocks]`.
    Clocks,
    /// The analog front end bend.
    Afe,
    /// The bus bend.
    Bus,
    /// The master-clock reclock bend, `[bend.clock]`.
    Clock,
    /// The processor overrides.
    Processor,
    /// The JPEG encoder, at the end of the processor panel.
    Jpeg,
    /// The frame-buffer SDRAM bend, `[bend.memory]`.
    Memory,
    /// The supply-rail bend, `[bend.rail]`, the last stage of the inspector.
    Power,
    /// The bender's hands during a video, `[drift]`, after the stages.
    Drift,
}

impl PanelId {
    /// Every panel, in the inspector's order; the JPEG encoder ends the processor panel.
    pub const ALL: [Self; 13] = [
        Self::Scene,
        Self::Optics,
        Self::Sensor,
        Self::Readout,
        Self::Clocks,
        Self::Afe,
        Self::Bus,
        Self::Clock,
        Self::Processor,
        Self::Jpeg,
        Self::Memory,
        Self::Power,
        Self::Drift,
    ];

    /// The panel's short name for command lines, such as `afe` or `jpeg`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Optics => "optics",
            Self::Sensor => "sensor",
            Self::Readout => "readout",
            Self::Clocks => "clocks",
            Self::Afe => "afe",
            Self::Bus => "bus",
            Self::Clock => "clock",
            Self::Processor => "processor",
            Self::Jpeg => "jpeg",
            Self::Memory => "memory",
            Self::Power => "power",
            Self::Drift => "drift",
        }
    }

    /// The panel's title in the inspector.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Scene => "Scene",
            Self::Optics => "Optics",
            Self::Sensor => "Sensor",
            Self::Readout => "Readout",
            Self::Clocks => "Clocks",
            Self::Afe => "Analog front end",
            Self::Bus => "Bus bend",
            Self::Clock => "Master clock",
            Self::Processor => "Processor",
            Self::Jpeg => "JPEG encoder",
            Self::Memory => "Memory",
            Self::Power => "Power",
            Self::Drift => "Drift",
        }
    }
}

/// A bend block of the inspector: a part of a panel with its own header, dice and reset.
///
/// Most blocks are one section of the preset, and the panels of the bus, the clocks,
/// the AFE, the master clock, the memory and the rail are each one block. Two panels
/// split a section: the optics panel's IR-cut filter and lens share `[bend.optics]`,
/// and the sensor panel's sensor bend and damaged array share `[bend.sensor]`, each
/// block writing its own fields. The processor panel is one block over the roller's
/// processor section, `[isp]` with the readout's JPEG quality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Block {
    /// The IR-cut filter and the scene's estimated infrared, in the optics panel.
    Filter,
    /// The lens's lateral colour and centring, in the optics panel.
    Lens,
    /// The sensor's temperature and substrate bias, with the exposure, in the sensor panel.
    SensorBend,
    /// The column and cluster defects, in the sensor panel.
    Damage,
    /// The light leak, in the sensor panel.
    Leak,
    /// The CCD's transfer clocks, the clocks panel.
    Clocks,
    /// The analog front end's bend, the head of the AFE panel.
    Afe,
    /// The reset gate, in the AFE panel.
    Reset,
    /// The serial link, in the AFE panel.
    Serial,
    /// The bus bend, its panel.
    Bus,
    /// The master clock's replacement oscillator, its panel.
    Reclock,
    /// The processor's settings and the JPEG quality, the processor panel.
    Processor,
    /// The frame-buffer SDRAM, its panel.
    Memory,
    /// The supply rail, the power panel.
    Rail,
}

impl Block {
    /// Every block, in the inspector's order.
    pub const ALL: [Self; 14] = [
        Self::Filter,
        Self::Lens,
        Self::SensorBend,
        Self::Damage,
        Self::Leak,
        Self::Clocks,
        Self::Afe,
        Self::Reset,
        Self::Serial,
        Self::Bus,
        Self::Reclock,
        Self::Processor,
        Self::Memory,
        Self::Rail,
    ];

    /// The block's short name for command lines, such as `lens` or `damage`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Filter => "filter",
            Self::Lens => "lens",
            Self::SensorBend => "sensor",
            Self::Damage => "damage",
            Self::Leak => "leak",
            Self::Clocks => "clocks",
            Self::Afe => "afe",
            Self::Reset => "reset",
            Self::Serial => "serial",
            Self::Bus => "bus",
            Self::Reclock => "clock",
            Self::Processor => "processor",
            Self::Memory => "memory",
            Self::Rail => "rail",
        }
    }

    /// The panel the block sits in.
    #[must_use]
    pub fn panel(self) -> PanelId {
        match self {
            Self::Filter | Self::Lens => PanelId::Optics,
            Self::SensorBend | Self::Damage | Self::Leak => PanelId::Sensor,
            Self::Clocks => PanelId::Clocks,
            Self::Afe | Self::Reset | Self::Serial => PanelId::Afe,
            Self::Bus => PanelId::Bus,
            Self::Reclock => PanelId::Clock,
            Self::Processor => PanelId::Processor,
            Self::Memory => PanelId::Memory,
            Self::Rail => PanelId::Power,
        }
    }

    /// The roller's section the block's fields belong to.
    #[must_use]
    pub fn section(self) -> Section {
        match self {
            Self::Filter | Self::Lens => Section::Optics,
            Self::SensorBend | Self::Damage => Section::Sensor,
            Self::Leak => Section::Leak,
            Self::Clocks => Section::Clocks,
            Self::Afe => Section::Afe,
            Self::Reset => Section::Reset,
            Self::Serial => Section::Serial,
            Self::Bus => Section::Bus,
            Self::Reclock => Section::Clock,
            Self::Processor => Section::Processor,
            Self::Memory => Section::Memory,
            Self::Rail => Section::Rail,
        }
    }

    /// The block's name as its header shows it.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Filter => PanelId::Optics.title(),
            Self::Lens => "Lens",
            Self::SensorBend => "Sensor bend",
            Self::Damage => "Damaged array",
            Self::Leak => "Light leak",
            Self::Clocks => PanelId::Clocks.title(),
            Self::Afe => PanelId::Afe.title(),
            Self::Reset => "Reset gate",
            Self::Serial => "Serial link",
            Self::Bus => PanelId::Bus.title(),
            Self::Reclock => PanelId::Clock.title(),
            Self::Processor => PanelId::Processor.title(),
            Self::Memory => PanelId::Memory.title(),
            Self::Rail => PanelId::Power.title(),
        }
    }

    /// The block's name by what it is, for its dice's and reset's hover text.
    #[must_use]
    pub fn subject(self) -> &'static str {
        match self {
            Self::Filter => "the IR-cut filter and the estimated infrared",
            Self::Lens => "the lens",
            Self::SensorBend => "the sensor's heat and bias, with the exposure",
            Self::Damage => "the damaged array",
            Self::Leak => "the light leak",
            Self::Clocks => "the transfer clocks",
            Self::Afe => "the analog front end's bend",
            Self::Reset => "the reset gate",
            Self::Serial => "the serial link",
            Self::Bus => "the bus bend",
            Self::Reclock => "the master clock",
            Self::Processor => "the processor's settings and the JPEG quality",
            Self::Memory => "the SDRAM",
            Self::Rail => "the supply rail",
        }
    }
}

/// Where the inspector scrolls to: a panel, or a block inside one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// The top of a panel.
    Panel(PanelId),
    /// The header of a block.
    Block(Block),
}

/// The panels that hold state the preset cannot: the eleven bends, the hands and the long edge.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Panels {
    /// The readout's long edge, kept at native resolution.
    pub readout: readout::ReadoutPanel,
    /// The IR-cut filter and the lens.
    pub optics: optics::OpticsPanel,
    /// The sensor bend and the damaged array, blocks in the sensor panel.
    pub sensor: sensor::SensorBendPanel,
    /// The light leak, a block in the sensor panel.
    pub leak: sensor::LeakPanel,
    /// The CCD transfer clock bend.
    pub clocks: clocks::ClocksPanel,
    /// The analog front end bend.
    pub afe: afe::AfePanel,
    /// The reset-gate bend, a block in the AFE panel.
    pub reset: afe::ResetPanel,
    /// The serial-link bend, a block in the AFE panel.
    pub serial: afe::SerialPanel,
    /// The bus bend.
    pub bus: bus::BusPanel,
    /// The master-clock reclock bend.
    pub reclock: reclock::ReclockPanel,
    /// The frame-buffer SDRAM bend.
    pub memory: memory::MemoryPanel,
    /// The supply-rail bend.
    pub rail: rail::RailPanel,
    /// The bender's hands during a video.
    pub drift: drift::DriftPanel,
}

impl Panels {
    /// The panels showing `preset`'s bends; bends it lacks keep their default settings, off.
    #[must_use]
    pub fn from_preset(preset: &Preset) -> Self {
        let mut panels = Self::default();
        panels.load(preset);
        panels
    }

    /// Sets every bend panel and the long edge from `preset`.
    pub fn load(&mut self, preset: &Preset) {
        self.readout.load(preset);
        self.optics.load(preset);
        self.sensor.load(preset);
        self.leak.load(preset);
        self.clocks.load(preset);
        self.afe.load(preset);
        self.reset.load(preset);
        self.serial.load(preset);
        self.bus.load(preset);
        self.reclock.load(preset);
        self.memory.load(preset);
        self.rail.load(preset);
        self.drift.load(preset);
    }

    /// Switches `block` off, returns it to the panel's fresh values and writes it into `preset`.
    ///
    /// The block's fields leave the preset: its section, or its share of a section two
    /// blocks split; every other byte stays. The sensor bend takes the exposure override
    /// with it, which the roller rolls with the bias, and the processor block clears
    /// `[isp]` and the JPEG quality.
    pub fn reset(&mut self, block: Block, preset: &mut Preset) {
        match block {
            Block::Filter => {
                let fresh = optics::OpticsPanel::default().bend;
                let bend = &mut self.optics.bend;
                self.optics.enabled = false;
                bend.ir_cut_pulled_frac = fresh.ir_cut_pulled_frac;
                bend.nir_weights = fresh.nir_weights;
                bend.foliage_nir = fresh.foliage_nir;
                bend.nir_scale = fresh.nir_scale;
                self.optics.apply(preset);
            }
            Block::Lens => {
                let fresh = optics::OpticsPanel::default().bend;
                self.optics.lens = false;
                self.optics.bend.lateral_ca_frac = fresh.lateral_ca_frac;
                self.optics.bend.decentre_frac = fresh.decentre_frac;
                self.optics.apply(preset);
            }
            Block::SensorBend => {
                let fresh = sensor::SensorBendPanel::default().bend;
                self.sensor.enabled = false;
                self.sensor.bend.temperature_c = fresh.temperature_c;
                self.sensor.bend.substrate_v = fresh.substrate_v;
                self.sensor.apply(preset);
                sensor::set_exposure(&mut preset.sensor, None);
            }
            Block::Damage => {
                let fresh = sensor::SensorBendPanel::default().bend;
                self.sensor.damaged = false;
                self.sensor.bend = vcb_core::preset::SensorBend {
                    temperature_c: self.sensor.bend.temperature_c,
                    substrate_v: self.sensor.bend.substrate_v,
                    ..fresh
                };
                self.sensor.apply(preset);
            }
            Block::Leak => {
                self.leak = sensor::LeakPanel::default();
                self.leak.apply(preset);
            }
            Block::Clocks => {
                self.clocks = clocks::ClocksPanel::default();
                self.clocks.apply(preset);
            }
            Block::Afe => {
                self.afe = afe::AfePanel::default();
                self.afe.apply(preset);
            }
            Block::Reset => {
                self.reset = afe::ResetPanel::default();
                self.reset.apply(preset);
            }
            Block::Serial => {
                self.serial = afe::SerialPanel::default();
                self.serial.apply(preset);
            }
            Block::Bus => {
                self.bus = bus::BusPanel::default();
                self.bus.apply(preset);
            }
            Block::Reclock => {
                self.reclock = reclock::ReclockPanel::default();
                self.reclock.apply(preset);
            }
            Block::Processor => {
                preset.isp = None;
                preset.readout.jpeg = None;
            }
            Block::Memory => {
                self.memory = memory::MemoryPanel::default();
                self.memory.apply(preset);
            }
            Block::Rail => {
                self.rail = rail::RailPanel::default();
                self.rail.apply(preset);
            }
        }
    }

    /// Writes every bend panel and the long edge into `preset`.
    pub fn apply(&self, preset: &mut Preset) {
        self.readout.apply(preset);
        self.optics.apply(preset);
        self.sensor.apply(preset);
        self.leak.apply(preset);
        self.clocks.apply(preset);
        self.afe.apply(preset);
        self.reset.apply(preset);
        self.serial.apply(preset);
        self.bus.apply(preset);
        self.reclock.apply(preset);
        self.memory.apply(preset);
        self.rail.apply(preset);
        self.drift.apply(preset);
    }

    /// Takes the hands off the knobs, returns them to the panel's fresh values and writes `[drift]` into `preset`.
    pub fn reset_hands(&mut self, preset: &mut Preset) {
        self.drift = drift::DriftPanel::default();
        self.drift.apply(preset);
    }
}

/// How a control shows a stored value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// As stored.
    Plain,
    /// The stored value times a factor: 100 for percent, the frame width for pixels.
    Times(f64),
    /// A transfer efficiency shown as the loss per transfer in parts per million.
    LossPpm,
}

impl Scale {
    /// The shown value of `stored`.
    #[must_use]
    pub fn show(self, stored: f64) -> f64 {
        match self {
            Self::Plain => stored,
            Self::Times(factor) => stored * factor,
            Self::LossPpm => (1.0 - stored) * 1e6,
        }
    }

    /// The stored value of `shown`.
    #[must_use]
    pub fn store(self, shown: f64) -> f64 {
        match self {
            Self::Plain => shown,
            Self::Times(factor) => shown / factor,
            Self::LossPpm => 1.0 - shown * 1e-6,
        }
    }
}

/// A slider's range in shown units, its scale, unit and precision.
#[derive(Debug, Clone, PartialEq)]
pub struct Knob {
    /// The slider's range, in shown units.
    pub range: RangeInclusive<f64>,
    /// Whether the slider is logarithmic.
    pub log: bool,
    /// The smallest positive value of a logarithmic slider whose range starts at zero.
    pub smallest: f64,
    /// How the stored value is shown.
    pub scale: Scale,
    /// The unit after the number, with its leading space.
    pub unit: Cow<'static, str>,
    /// Decimals shown; `None` shows three significant digits.
    pub decimals: Option<usize>,
    /// What the field shows for zero instead of a number and the unit, if anything.
    pub zero: Option<&'static str>,
}

impl Knob {
    /// A linear knob over `range` in `unit`, shown with `decimals` decimals.
    #[must_use]
    pub const fn linear(range: RangeInclusive<f64>, unit: &'static str, decimals: usize) -> Self {
        Self {
            range,
            log: false,
            smallest: 0.0,
            scale: Scale::Plain,
            unit: Cow::Borrowed(unit),
            decimals: Some(decimals),
            zero: None,
        }
    }

    /// A logarithmic knob over `range` in `unit`, shown with three significant digits.
    ///
    /// A range that starts at zero reaches down to `smallest`, then zero.
    #[must_use]
    pub const fn log(range: RangeInclusive<f64>, smallest: f64, unit: &'static str) -> Self {
        Self {
            range,
            log: true,
            smallest,
            scale: Scale::Plain,
            unit: Cow::Borrowed(unit),
            decimals: None,
            zero: None,
        }
    }

    /// The same knob showing the stored value through `scale`.
    #[must_use]
    pub const fn scaled(mut self, scale: Scale) -> Self {
        self.scale = scale;
        self
    }

    /// The same knob with `decimals` decimals.
    #[must_use]
    pub const fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = Some(decimals);
        self
    }

    /// The same knob showing `text` for zero, such as "free-running" for a window of 0 px.
    #[must_use]
    pub const fn zero_reads(mut self, text: &'static str) -> Self {
        self.zero = Some(text);
        self
    }

    /// The text the knob's field shows for `shown`, a value in shown units.
    #[must_use]
    pub fn format(&self, shown: f64) -> String {
        if let Some(zero) = self.zero
            && shown == 0.0
        {
            return zero.to_owned();
        }
        let number = match self.decimals {
            Some(decimals) => format!("{shown:.decimals$}"),
            None => significant(shown, 3),
        };
        format!("{number}{}", self.unit)
    }

    /// The value in shown units that `text`, typed into the field, stands for.
    ///
    /// Takes a number with or without the unit, or the zero text.
    #[must_use]
    pub fn parse(&self, text: &str) -> Option<f64> {
        let text = text.trim();
        if self
            .zero
            .is_some_and(|zero| text.eq_ignore_ascii_case(zero))
        {
            return Some(0.0);
        }
        let number: String = text
            .strip_suffix(self.unit.trim())
            .unwrap_or(text)
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| if c == '−' { '-' } else { c })
            .collect();
        number.parse().ok()
    }
}

/// How a panel shows one numeric field of the core's range table.
///
/// The field's bounds, scale (linear or logarithmic, with its smallest step), default
/// and unit come from the [`Ranges`] of the camera, keyed by the field's path in the
/// preset file; the dial adds what the panel chooses: a display scale such as percent
/// or milliseconds with the unit that goes with it, the decimals, and a word for zero.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dial {
    /// The field's key in the range table, such as `bend.rail.load_ma`.
    pub key: &'static str,
    /// How the stored value is shown.
    pub scale: Scale,
    /// The unit shown after the number, with its leading space; `None` shows the table's.
    pub unit: Option<&'static str>,
    /// Decimals shown; `None` shows three significant digits.
    pub decimals: Option<usize>,
    /// What the field shows for zero instead of a number and the unit, if anything.
    pub zero: Option<&'static str>,
}

impl Dial {
    /// The field `key` shown as stored, in the table's unit, with three significant digits.
    #[must_use]
    pub const fn new(key: &'static str) -> Self {
        Self {
            key,
            scale: Scale::Plain,
            unit: None,
            decimals: None,
            zero: None,
        }
    }

    /// The same dial showing the value through `scale`, in `unit`.
    #[must_use]
    pub const fn shown(mut self, scale: Scale, unit: &'static str) -> Self {
        self.scale = scale;
        self.unit = Some(unit);
        self
    }

    /// The same dial showing `unit` instead of the table's, as for a ratio shown as a factor.
    #[must_use]
    pub const fn unit(mut self, unit: &'static str) -> Self {
        self.unit = Some(unit);
        self
    }

    /// The same dial with `decimals` decimals.
    #[must_use]
    pub const fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = Some(decimals);
        self
    }

    /// The same dial showing `text` for zero.
    #[must_use]
    pub const fn zero_reads(mut self, text: &'static str) -> Self {
        self.zero = Some(text);
        self
    }

    /// The field's numeric range in `ranges`.
    ///
    /// A field of the `[drift]` section (`drift.wander_frac`) takes the table's drift
    /// ranges, which lie outside its sections ([`Ranges::drift`]).
    ///
    /// # Panics
    ///
    /// Panics if the table has no numeric range under the dial's key: a panel naming a
    /// field the core does not know is a bug.
    #[must_use]
    pub fn number(self, ranges: &Ranges) -> &Number {
        let Some((number, _)) = field(ranges, self.key) else {
            panic!("the range table has no numeric range {:?}", self.key)
        };
        number
    }

    /// The value the preset holds when it does not write the field: the camera's own for an override.
    ///
    /// # Panics
    ///
    /// Panics as [`Dial::number`] does.
    #[must_use]
    pub fn default(self, ranges: &Ranges) -> f64 {
        self.number(ranges).default
    }

    /// The knob over the field's range, shown as the dial says.
    ///
    /// The bounds are the table's through the display scale (a loss in parts per million
    /// turns them round), the slider is logarithmic where the table's scale is, down to
    /// its smallest step, and the unit is the dial's or the table's.
    ///
    /// # Panics
    ///
    /// Panics as [`Dial::number`] does.
    #[must_use]
    pub fn knob(self, ranges: &Ranges) -> Knob {
        let (number, table_unit) = field(ranges, self.key)
            .unwrap_or_else(|| panic!("the range table has no numeric range {:?}", self.key));
        let (low, high) = (self.scale.show(number.min), self.scale.show(number.max));
        let (log, smallest) = match number.scale {
            random::Scale::Linear => (false, 0.0),
            random::Scale::Log { smallest } => (true, self.scale.show(smallest)),
            random::Scale::LogLoss { smallest } => (true, self.scale.show(1.0 - smallest)),
        };
        let unit = match (self.unit, table_unit) {
            (Some(unit), _) => Cow::Borrowed(unit),
            (None, "") => Cow::Borrowed(""),
            (None, unit) => Cow::Owned(format!(" {unit}")),
        };
        Knob {
            range: low.min(high)..=low.max(high),
            log,
            smallest,
            scale: self.scale,
            unit,
            decimals: self.decimals,
            zero: self.zero,
        }
    }
}

/// The numeric range of the field `key` in `ranges` and its unit, a `[drift]` field's among them.
fn field<'a>(ranges: &'a Ranges, key: &str) -> Option<(&'a Number, &'static str)> {
    if let Some(name) = key.strip_prefix("drift.") {
        let drift = ranges.drift();
        return match name {
            "wander_frac" => Some((&drift.wander_frac, "")),
            "speed_hz" => Some((&drift.speed_hz, "Hz")),
            "jog_hz" => Some((&drift.jog_hz, "Hz")),
            _ => None,
        };
    }
    let range = ranges.get(key)?;
    Some((range.number()?, range.unit()))
}

/// Every knob of the panels over a field of the range table, the processor's radii in pixels of a frame one pixel wide.
#[must_use]
pub fn dials() -> Vec<Dial> {
    let mut dials = Vec::with_capacity(96);
    dials.extend(optics::DIALS);
    dials.extend(sensor::DIALS);
    dials.extend(clocks::DIALS);
    dials.extend(afe::DIALS);
    dials.extend(bus::DIALS);
    dials.extend(reclock::DIALS);
    dials.extend(isp::Field::ALL.map(isp::Field::dial));
    dials.extend(memory::DIALS);
    dials.extend(rail::DIALS);
    dials.extend(drift::DIALS);
    dials
}

/// A knob a panel drew in one pass, with the key of the field it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    /// The field's key in the range table.
    pub key: &'static str,
    /// The knob as drawn.
    pub knob: Knob,
}

/// What a block header's dice or reset asked for, or the drift panel's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ask {
    /// Roll the block anew at the bench's severity band.
    Roll(Block),
    /// Switch the block off and return it to the panel's fresh values.
    Reset(Block),
    /// Roll the bender's hands anew at the bench's severity band.
    RollHands,
    /// Take the hands off the knobs and return them to the panel's fresh values.
    ResetHands,
}

/// What the panels share in one pass: the range table, the band, the block to reveal.
///
/// The bench makes every knob of the panels from the camera's [`Ranges`] and keeps a
/// list of them ([`Bench::drawn`]), and collects what a block header's dice or reset
/// asked for ([`Bench::asked`]), which the app carries out once the panels are drawn.
#[derive(Debug)]
pub struct Bench<'a> {
    ranges: &'a Ranges,
    band: Band,
    reveal: Option<Target>,
    asked: Option<Ask>,
    drawn: Vec<Drawn>,
}

impl<'a> Bench<'a> {
    /// A bench over `ranges`, rolling within `band`, scrolling to `reveal` if given.
    #[must_use]
    pub fn new(ranges: &'a Ranges, band: Band, reveal: Option<Target>) -> Self {
        Self {
            ranges,
            band,
            reveal,
            asked: None,
            drawn: Vec::with_capacity(96),
        }
    }

    /// The camera's range table.
    #[must_use]
    pub fn ranges(&self) -> &'a Ranges {
        self.ranges
    }

    /// The severity band the dice roll within.
    #[must_use]
    pub fn band(&self) -> Band {
        self.band
    }

    /// The knob of `dial`, recorded as drawn in this pass.
    pub fn knob(&mut self, dial: &Dial) -> Knob {
        let knob = dial.knob(self.ranges);
        self.drawn.push(Drawn {
            key: dial.key,
            knob: knob.clone(),
        });
        knob
    }

    /// The value the preset holds when it does not write the field of `dial`.
    #[must_use]
    pub fn default(&self, dial: &Dial) -> f64 {
        dial.default(self.ranges)
    }

    /// Whether the inspector scrolls to `target` in this pass.
    #[must_use]
    pub fn reveals(&self, target: Target) -> bool {
        self.reveal == Some(target)
    }

    /// Scrolls the inspector so that the next widget is at the top, if this pass reveals `block`.
    pub fn reveal(&self, ui: &mut Ui, block: Block) {
        if self.reveals(Target::Block(block)) {
            ui.scroll_to_cursor(Some(Align::TOP));
        }
    }

    /// Records that a block's dice or reset was clicked.
    pub fn ask(&mut self, ask: Ask) {
        self.asked = Some(ask);
    }

    /// What a block header's dice or reset asked for in this pass, if anything.
    #[must_use]
    pub fn asked(&self) -> Option<Ask> {
        self.asked
    }

    /// The knobs drawn in this pass, in order.
    #[must_use]
    pub fn drawn(&self) -> &[Drawn] {
        &self.drawn
    }

    /// Takes the knobs drawn in this pass.
    #[must_use]
    pub fn take_drawn(&mut self) -> Vec<Drawn> {
        std::mem::take(&mut self.drawn)
    }
}

/// A slider with a numeric field over `value`, shown through `knob`.
///
/// The stored value changes only when the user moves the slider or types a number,
/// so a value loaded from a preset survives the round trip through the display scale.
pub fn knob(ui: &mut Ui, value: &mut f64, knob: &Knob) -> Response {
    let scale = knob.scale;
    let mut slider = Slider::from_get_set(knob.range.clone(), move |shown: Option<f64>| {
        if let Some(shown) = shown {
            *value = scale.store(shown);
        }
        scale.show(*value)
    })
    .logarithmic(knob.log)
    .clamping(SliderClamping::Edits);
    if knob.log && *knob.range.start() <= 0.0 {
        slider = slider.smallest_positive(knob.smallest);
    }
    if let Some(decimals) = knob.decimals {
        slider = slider.fixed_decimals(decimals);
    }
    slider = if knob.zero.is_some() {
        // The formatter writes the unit itself, so zero can read as a word without one.
        slider
            .custom_formatter(|shown, _| knob.format(shown))
            .custom_parser(|text| knob.parse(text))
    } else {
        let slider = slider.suffix(knob.unit.as_ref());
        match knob.decimals {
            Some(_) => slider,
            None => slider.custom_formatter(|shown, _| significant(shown, 3)),
        }
    };
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.x = VALUE_WIDTH;
        ui.add(slider)
    })
    .inner
}

/// The label cell of a panel row, [`LABEL_WIDTH`] wide.
pub fn row_label(ui: &mut Ui, text: &str) -> Response {
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(
        egui::vec2(LABEL_WIDTH, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(LABEL_WIDTH);
            ui.label(text)
        },
    )
    .inner
}

/// A grid of panel rows: label, control, and a column for reset buttons.
pub fn grid<R>(ui: &mut Ui, id: &str, rows: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Grid::new(id)
        .num_columns(3)
        .spacing([theme::GRID, theme::GRID * 0.75])
        .show(ui, rows)
        .inner
}

/// A grid row with a label and a knob over `value`.
pub fn knob_row(
    ui: &mut Ui,
    edit: &mut Edit,
    label: &str,
    hover: &str,
    value: &mut f64,
    spec: &Knob,
) {
    row_label(ui, label).on_hover_text(hover);
    edit.record(&knob(ui, value, spec).on_hover_text(hover));
    ui.label("");
    ui.end_row();
}

/// A grid row whose value may be the camera's own, as `None`.
///
/// The camera's value `default` is shown dimmed; moving the knob sets the value, and
/// the reset button returns it to `None`.
pub fn override_row(
    ui: &mut Ui,
    edit: &mut Edit,
    label: &str,
    hover: &str,
    value: &mut Option<f64>,
    default: f64,
    spec: &Knob,
) {
    row_label(ui, label).on_hover_text(hover);
    let touched = value.is_some();
    let mut shown = value.unwrap_or(default);
    let response = ui
        .scope(|ui| {
            if !touched {
                ui.multiply_opacity(DEFAULT_OPACITY);
            }
            knob(ui, &mut shown, spec)
        })
        .inner
        .on_hover_text(hover);
    if response.changed() {
        *value = Some(shown);
    }
    edit.record(&response);
    if reset_button(ui, touched).clicked() {
        *value = None;
        edit.changed = true;
    }
    ui.end_row();
}

/// A grid row with a choice whose value may be the camera's own, as `None`.
///
/// The camera's choice `default` is shown dimmed; picking an option sets the value,
/// and the reset button returns it to `None`.
pub fn override_choice<T: PartialEq + Copy>(
    ui: &mut Ui,
    edit: &mut Edit,
    label: &str,
    hover: &str,
    value: &mut Option<T>,
    default: T,
    options: &[(T, &str)],
) {
    row_label(ui, label).on_hover_text(hover);
    let touched = value.is_some();
    let mut shown = value.unwrap_or(default);
    let response = ui
        .scope(|ui| {
            if !touched {
                ui.multiply_opacity(DEFAULT_OPACITY);
            }
            choice(ui, &mut shown, options)
        })
        .inner
        .on_hover_text(hover);
    if response.changed() {
        *value = Some(shown);
    }
    edit.record(&response);
    if reset_button(ui, touched).clicked() {
        *value = None;
        edit.changed = true;
    }
    ui.end_row();
}

/// A small button that returns a value to the camera's own; disabled while it is.
pub fn reset_button(ui: &mut Ui, enabled: bool) -> Response {
    ui.add_enabled(enabled, Button::new("↺").small())
        .on_hover_text("Back to the camera's value")
        .on_disabled_hover_text("The camera's own value; move the control to override it")
}

/// A read-only grid row: a label and a value.
pub fn value_row(ui: &mut Ui, label: &str, value: &str, hover: &str) {
    row_label(ui, label).on_hover_text(hover);
    ui.label(RichText::new(value).color(theme::TEXT_WEAK))
        .on_hover_text(hover);
    ui.label("");
    ui.end_row();
}

/// A grid row with a hint in the control column.
pub fn hint_row(ui: &mut Ui, text: &str) {
    ui.label("");
    hint(ui, text);
    ui.label("");
    ui.end_row();
}

/// A panel title with an optional power switch on the right; returns the switch's response.
pub fn header(
    ui: &mut Ui,
    text: &str,
    power_switch: Option<(&mut bool, &str)>,
) -> Option<Response> {
    ui.horizontal(|ui| {
        title(ui, text);
        power_switch.map(|(on, label)| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                power(ui, on, label)
            })
            .inner
        })
    })
    .inner
}

/// A bend panel's title with its dice and reset, and its power switch with its position named.
///
/// `part` names what the switch moves, such as "IR-cut filter", and `positions` its
/// off and on positions, such as "seated" and "pulled". The title is the block's.
pub fn bend_header(
    ui: &mut Ui,
    bench: &mut Bench<'_>,
    block: Block,
    on: &mut bool,
    part: &str,
    positions: [&str; 2],
) -> Response {
    bench.reveal(ui, block);
    ui.horizontal(|ui| {
        title(ui, block.title());
        tools(ui, bench, block);
        named_power(ui, on, part, positions)
    })
    .inner
}

/// A bend panel's title with its dice and reset and a plain power switch, `hover` naming it.
pub fn plain_bend_header(
    ui: &mut Ui,
    bench: &mut Bench<'_>,
    block: Block,
    on: &mut bool,
    hover: &str,
) -> Response {
    bench.reveal(ui, block);
    ui.horizontal(|ui| {
        title(ui, block.title());
        tools(ui, bench, block);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            power(ui, on, hover)
        })
        .inner
    })
    .inner
}

/// A panel's title with the dice and reset of the block it is, for a panel without a switch.
pub fn tools_header(ui: &mut Ui, bench: &mut Bench<'_>, block: Block) {
    bench.reveal(ui, block);
    ui.horizontal(|ui| {
        title(ui, block.title());
        tools(ui, bench, block);
    });
}

/// A bend block's subsection label with its dice, reset and power switch, as [`bend_header`] for a panel.
///
/// For a bend with a section of its own inside another stage's panel, such as the
/// sensor bend in the sensor panel.
pub fn block_header(
    ui: &mut Ui,
    bench: &mut Bench<'_>,
    block: Block,
    on: &mut bool,
    part: &str,
    positions: [&str; 2],
) -> Response {
    ui.add_space(SECTION_GAP);
    bench.reveal(ui, block);
    ui.horizontal(|ui| {
        section_label(ui, block.title());
        tools(ui, bench, block);
        named_power(ui, on, part, positions)
    })
    .inner
}

/// A block's dice and reset, after its title; a click is recorded on the bench.
fn tools(ui: &mut Ui, bench: &mut Bench<'_>, block: Block) {
    tools_for(
        ui,
        bench,
        block.subject(),
        Ask::Roll(block),
        Ask::Reset(block),
    );
}

/// A die and a reset for `subject`, after a title; a click leaves `roll` or `reset` on the bench.
pub fn tools_for(ui: &mut Ui, bench: &mut Bench<'_>, subject: &str, roll: Ask, reset: Ask) {
    ui.spacing_mut().item_spacing.x = theme::GRID * 0.5;
    let roll_hover = format!(
        "Roll {subject} anew at the {} severity; everything else stays as it is",
        bench.band()
    );
    if dice(ui, &roll_hover).clicked() {
        bench.ask(roll);
    }
    let reset_hover = format!(
        "Reset {subject}: switched off and back to the panel's fresh values, its section out of the preset"
    );
    if ui
        .add(Button::new("↺").small())
        .on_hover_text(reset_hover)
        .clicked()
    {
        bench.ask(reset);
    }
}

/// Edge of the dice's face, in points.
const DICE_SIZE: f32 = theme::GRID * 2.25;

/// A small die, the button that rolls a block anew; `hover` says what it rolls.
pub fn dice(ui: &mut Ui, hover: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(DICE_SIZE, DICE_SIZE), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, "Roll"));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let visuals = ui.style().interact(&response);
        let colour = if response.hovered() {
            theme::ACCENT
        } else {
            theme::TEXT
        };
        let face = rect.shrink(1.0);
        painter.rect(
            face,
            CornerRadius::same(3),
            visuals.weak_bg_fill,
            Stroke::new(1.0, colour),
            StrokeKind::Inside,
        );
        // Five pips, as a die's five face.
        let reach = face.width() * 0.25;
        let pip = face.width() * 0.09;
        for (x, y) in [
            (-1.0, -1.0),
            (1.0, -1.0),
            (0.0, 0.0),
            (-1.0, 1.0),
            (1.0, 1.0),
        ] {
            painter.circle_filled(face.center() + egui::vec2(x, y) * reach, pip, colour);
        }
    }
    response.on_hover_text(hover)
}

/// A power switch at the right of the row with its position named beside it.
fn named_power(ui: &mut Ui, on: &mut bool, part: &str, positions: [&str; 2]) -> Response {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let hover = format!("{part}: {} or {}", positions[0], positions[1]);
        let response = power(ui, on, &hover);
        let position = if *on { positions[1] } else { positions[0] };
        ui.label(
            RichText::new(format!("{part} {position}"))
                .small()
                .color(theme::label_colour(*on)),
        )
        .on_hover_text(hover);
        response
    })
    .inner
}

/// A grid row over a value the preset always stores, dimmed while it equals the camera's.
///
/// For a value such as an oscillator's frequency, which the preset must hold even at
/// the camera's own `default`: the knob is dimmed while the value equals it, and the
/// reset button returns it there.
pub fn default_row(
    ui: &mut Ui,
    edit: &mut Edit,
    label: &str,
    hover: &str,
    value: &mut f64,
    default: f64,
    spec: &Knob,
) {
    let mut slot = value.total_cmp(&default).is_ne().then_some(*value);
    let before = slot;
    override_row(ui, edit, label, hover, &mut slot, default, spec);
    if slot != before {
        *value = slot.unwrap_or(default);
    }
}

/// A drop-down choice among `options`; the response reports a change of `value`.
pub fn dropdown<T: PartialEq + Copy, S: AsRef<str>>(
    ui: &mut Ui,
    id: impl egui::AsIdSalt,
    value: &mut T,
    options: &[(T, S)],
    width: f32,
) -> Response {
    let selected = options
        .iter()
        .find(|(option, _)| option == value)
        .map_or("", |(_, label)| label.as_ref());
    let mut picked = None;
    let mut response = ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(width)
        .show_ui(ui, |ui| {
            for (option, label) in options {
                if ui
                    .selectable_label(option == value, label.as_ref())
                    .clicked()
                {
                    picked = Some(*option);
                }
            }
        })
        .response;
    if let Some(option) = picked
        && option != *value
    {
        *value = option;
        response.mark_changed();
    }
    response
}

/// Formats `value` with `digits` significant digits, without an exponent.
#[must_use]
pub fn significant(value: f64, digits: u8) -> String {
    if value == 0.0 || !value.is_finite() {
        return format!("{value}");
    }
    let magnitude = math::log10(value.abs()).floor() as i32;
    let decimals = usize::try_from(i32::from(digits) - 1 - magnitude).unwrap_or(0);
    format!("{value:.decimals$}")
}

/// A panel title.
pub fn title(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .text_style(TextStyle::Heading)
            .color(theme::TEXT),
    );
}

/// Space above a subsection label, in points.
pub const SECTION_GAP: f32 = theme::GRID * 0.5;

/// A subsection label inside a panel, named after the part of the circuit.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(SECTION_GAP);
    section_label(ui, text);
}

/// The text of a subsection label, without the space above it.
pub fn section_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).strong().color(theme::TEXT));
}

/// A weak explanatory line.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(theme::TEXT_WEAK));
}

/// A two-position slide switch between `left` (false) and `right` (true).
///
/// The label of the selected position is bright and the other weak, so the switch
/// reads like the front panel's engraving.
pub fn switch(ui: &mut Ui, value: &mut bool, left: &str, right: &str) -> Response {
    let font = TextStyle::Body.resolve(ui.style());
    let left_text =
        ui.painter()
            .layout_no_wrap(left.to_owned(), font.clone(), theme::label_colour(!*value));
    let right_text =
        ui.painter()
            .layout_no_wrap(right.to_owned(), font, theme::label_colour(*value));
    let track = egui::vec2(theme::GRID * 4.0, theme::GRID * 2.0);
    let gap = theme::GRID;
    let height = track.y.max(left_text.size().y);
    let size = egui::vec2(
        left_text.size().x + gap + track.x + gap + right_text.size().x,
        height,
    );
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let selected = *value;
    response.widget_info(|| {
        WidgetInfo::selected(
            egui::Role::Switch,
            true,
            selected,
            format!("{left} or {right}"),
        )
    });
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let position = ui.ctx().animate_bool_responsive(response.id, selected);
        let left_pos = egui::pos2(rect.left(), rect.center().y - left_text.size().y / 2.0);
        let left_width = left_text.size().x;
        painter.galley(left_pos, left_text, theme::TEXT);
        let track_rect = egui::Rect::from_min_size(
            egui::pos2(
                rect.left() + left_width + gap,
                rect.center().y - track.y / 2.0,
            ),
            track,
        );
        let visuals = ui.style().interact(&response);
        painter.rect(
            track_rect,
            CornerRadius::same((track.y / 2.0) as u8),
            theme::SLOT,
            Stroke::new(1.0, outline(&response)),
            StrokeKind::Inside,
        );
        let radius = track.y / 2.0 - 2.0;
        let knob_x = egui::lerp(
            (track_rect.left() + radius + 2.0)..=(track_rect.right() - radius - 2.0),
            position,
        );
        painter.circle_filled(
            egui::pos2(knob_x, track_rect.center().y),
            radius,
            visuals.fg_stroke.color,
        );
        let right_pos = egui::pos2(
            track_rect.right() + gap,
            rect.center().y - right_text.size().y / 2.0,
        );
        painter.galley(right_pos, right_text, theme::TEXT);
    }
    response
}

/// An on-off switch whose track lights in the accent colour when on.
pub fn power(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let size = egui::vec2(theme::GRID * 4.0, theme::GRID * 2.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let state = *on;
    response.widget_info(|| WidgetInfo::selected(egui::Role::Switch, true, state, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let position = ui.ctx().animate_bool_responsive(response.id, state);
        let fill = theme::SLOT.lerp_to_gamma(theme::ACCENT_FAINT, position);
        let visuals = ui.style().interact(&response);
        let stroke = if state {
            theme::ACCENT
        } else {
            outline(&response)
        };
        painter.rect(
            rect,
            CornerRadius::same((size.y / 2.0) as u8),
            fill,
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        let radius = size.y / 2.0 - 2.0;
        let knob_x = egui::lerp(
            (rect.left() + radius + 2.0)..=(rect.right() - radius - 2.0),
            position,
        );
        let knob = if state {
            theme::ACCENT
        } else {
            visuals.fg_stroke.color
        };
        painter.circle_filled(egui::pos2(knob_x, rect.center().y), radius, knob);
    }
    response.on_hover_text(label)
}

/// A row of mutually exclusive choices; returns the union of the buttons' responses.
pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::GRID * 0.5;
        let mut response: Option<Response> = None;
        for &(option, label) in options {
            let button = ui.selectable_value(value, option, label);
            response = Some(match response {
                Some(previous) => previous | button,
                None => button,
            });
        }
        response.unwrap_or_else(|| ui.label(""))
    })
    .inner
}

/// A small label centred at `pos`, for pin names under the switches.
pub(crate) fn pin_label(ui: &Ui, pos: egui::Pos2, text: &str, colour: Color32) {
    ui.painter().text(
        pos,
        Align2::CENTER_TOP,
        text,
        TextStyle::Small.resolve(ui.style()),
        colour,
    );
}

/// The outline of a switch's track: brighter under the pointer.
pub(crate) fn outline(response: &Response) -> Color32 {
    if response.hovered() {
        theme::TEXT_WEAK
    } else {
        theme::LINE
    }
}
