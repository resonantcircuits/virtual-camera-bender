//! The `[bend.sensor]` section: the sensor heated or cooled, its substrate bias turned, its array damaged.

use crate::Error;
use crate::sensor::{MAX_SUBSTRATE_V, MAX_TEMPERATURE_C, MIN_TEMPERATURE_C};
use crate::validate::{positive, within};

/// Largest accepted density of each kind of defect, per megapixel of the native sensor.
///
/// At 100 per megapixel the A520 has 387 defects of a kind, every sixth column a
/// broken register: a sensor beyond use, and a typo beyond.
const MAX_DEFECTS_PER_MPIX: f64 = 100.0;

/// Largest accepted trap capacity in electrons.
///
/// About eight full wells of the A520: a trap that swallows whole packets at every
/// signal is a blocked register, which has its own field.
const MAX_TRAP_CAPACITY_E: f64 = 150_000.0;

/// The `[bend.sensor]` section: the CCD's temperature and its substrate bias.
///
/// Two things a bender does to the sensor itself. A heat gun or freeze spray moves its
/// temperature, and with it the dark current, which doubles every `[sensor]
/// dark_doubling_c` degrees, the output amplifier's glow at the readout's first corner
/// and the read noise. A pot on the substrate bias (VSUB) moves the vertical overflow
/// drain's barrier: a raised bias lowers it, so the well shrinks and highlights clip
/// early while the drain takes the excess; a lowered bias raises it, so the well
/// deepens, the drain stops taking the excess and highlights bloom along the columns,
/// and in movie mode the electronic shutter, which pulses the substrate, no longer
/// clears the photodiodes and the smear grows. See [`sensor`](crate::sensor).
///
/// Damage to the array itself, from static discharge, age or a dropped camera, shows
/// as column and cluster defects. A clean A520 has its factory defects concealed, so
/// the camera's nominal is none. Each density counts defects per megapixel of the
/// camera's native sensor; the sites, kinds and strengths are hashed from the camera's
/// `unit_seed`, so a unit keeps its defects, and the virtual sensor shows them at the
/// same places at every size. A blocked vertical register darkens its column from the
/// defect to the edge away from the readout, a leaking site in the register brightens
/// it, a trap takes the first electrons of every packet that crosses it and releases
/// them slowly, so the column darkens where the signal is low and trails behind
/// bright runs, and a cluster is a few adjacent photosites dead or hot together. See
/// [`sensor`](crate::sensor).
///
/// Every field is optional; `None` keeps the camera's value and a density of 0 adds
/// no defect, so the default section is the unmodified camera and renders the same
/// bytes as no section.
///
/// ```toml
/// [bend.sensor]
/// temperature_c = 70.0          # a heat gun on the sensor; the camera's reference is 25
/// substrate_v = 13.5            # the VSUB pot 1.5 V above the nominal 12 V
/// dead_columns_per_mpix = 1.0   # blocked vertical registers: dark to the far edge
/// hot_columns_per_mpix = 0.5    # leaking register sites: bright to the far edge
/// trap_columns_per_mpix = 1.0   # charge traps in the registers
/// trap_capacity_e = 500.0       # electrons a trap takes from each packet
/// dead_clusters_per_mpix = 2.0  # clusters of dead photosites
/// hot_clusters_per_mpix = 2.0   # clusters of hot photosites
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default, deny_unknown_fields))]
pub struct SensorBend {
    /// Temperature of the sensor in degrees Celsius, in `[-40, 150]`.
    ///
    /// `None` keeps the camera's `[sensor] reference_temp_c`, the temperature its dark
    /// current and read noise are given at.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub temperature_c: Option<f64>,
    /// Substrate bias of the CCD in volts, in `[0, 30]`.
    ///
    /// `None` keeps the camera's nominal `[sensor] substrate_v`.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub substrate_v: Option<f64>,
    /// Blocked or shorted vertical registers per megapixel of the native sensor, in `[0, 100]`.
    ///
    /// No packet from beyond the defect reaches the horizontal register, so the column
    /// is dark from the defect to the edge away from the readout, whatever the light.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "is_zero"))]
    pub dead_columns_per_mpix: f64,
    /// Leaking sites in the vertical registers per megapixel of the native sensor, in `[0, 100]`.
    ///
    /// Each adds its charge to every packet that crosses it, so the column is bright
    /// from the defect to the edge away from the readout. Its charge is a dark current
    /// and follows the sensor's temperature.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "is_zero"))]
    pub hot_columns_per_mpix: f64,
    /// Charge traps in the vertical registers per megapixel of the native sensor, in `[0, 100]`.
    ///
    /// Each takes up to its capacity from every packet that crosses it and releases
    /// what it holds slowly into the packets after, so the column is dark beyond the
    /// trap where the signal is low and trails behind bright runs.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "is_zero"))]
    pub trap_columns_per_mpix: f64,
    /// Electrons a trap takes from each packet, the unit's traps spread around it; positive.
    ///
    /// At most 150,000. `None` is 500 electrons, 4 % of reference white's charge.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub trap_capacity_e: Option<f64>,
    /// Clusters of dead photosites per megapixel of the native sensor, in `[0, 100]`.
    ///
    /// A few adjacent photodiodes that collect nothing.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "is_zero"))]
    pub dead_clusters_per_mpix: f64,
    /// Clusters of hot photosites per megapixel of the native sensor, in `[0, 100]`.
    ///
    /// A few adjacent photodiodes with a dark current that fills a tenth of the well
    /// to twice it at the nominal exposure and reference temperature, growing with
    /// both.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "is_zero"))]
    pub hot_clusters_per_mpix: f64,
}

/// Returns whether a density is zero, the default a preset file leaves out.
#[cfg(feature = "serde")]
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

impl SensorBend {
    /// Checks every value of the section.
    pub(crate) fn validate(&self) -> Result<(), Error> {
        if let Some(temperature_c) = self.temperature_c {
            within(
                "bend.sensor.temperature_c",
                temperature_c,
                MIN_TEMPERATURE_C,
                MAX_TEMPERATURE_C,
            )?;
        }
        if let Some(substrate_v) = self.substrate_v {
            within("bend.sensor.substrate_v", substrate_v, 0.0, MAX_SUBSTRATE_V)?;
        }
        for (field, density) in [
            (
                "bend.sensor.dead_columns_per_mpix",
                self.dead_columns_per_mpix,
            ),
            (
                "bend.sensor.hot_columns_per_mpix",
                self.hot_columns_per_mpix,
            ),
            (
                "bend.sensor.trap_columns_per_mpix",
                self.trap_columns_per_mpix,
            ),
            (
                "bend.sensor.dead_clusters_per_mpix",
                self.dead_clusters_per_mpix,
            ),
            (
                "bend.sensor.hot_clusters_per_mpix",
                self.hot_clusters_per_mpix,
            ),
        ] {
            within(field, density, 0.0, MAX_DEFECTS_PER_MPIX)?;
        }
        if let Some(capacity_e) = self.trap_capacity_e {
            positive("bend.sensor.trap_capacity_e", capacity_e)?;
            within(
                "bend.sensor.trap_capacity_e",
                capacity_e,
                0.0,
                MAX_TRAP_CAPACITY_E,
            )?;
        }
        Ok(())
    }

    /// Returns whether the section damages the array: any defect density above zero.
    #[must_use]
    pub fn has_defects(&self) -> bool {
        [
            self.dead_columns_per_mpix,
            self.hot_columns_per_mpix,
            self.trap_columns_per_mpix,
            self.dead_clusters_per_mpix,
            self.hot_clusters_per_mpix,
        ]
        .iter()
        .any(|&density| density > 0.0)
    }
}
