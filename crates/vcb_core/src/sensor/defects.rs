//! Column and cluster defects of a damaged CCD, resolved onto the virtual sensor.
//!
//! The model and its formulas are documented in the [`sensor`](super) module header,
//! under "Column and cluster defects".

use crate::Camera;
use crate::Timing;
use crate::math;
use crate::noise;
use crate::plane::Plane;
use crate::preset::SensorBend;
use crate::readout::Direction;

/// Salt of the unit's blocked vertical registers.
const SALT_BLOCKED: u32 = noise::salt("sensor.defect.blocked");

/// Salt of the unit's leaking register sites.
const SALT_LEAKING: u32 = noise::salt("sensor.defect.leaking");

/// Salt of the unit's register traps.
const SALT_TRAP: u32 = noise::salt("sensor.defect.trap");

/// Salt of the unit's clusters of dead photosites.
const SALT_DEAD_CLUSTER: u32 = noise::salt("sensor.defect.dead-cluster");

/// Salt of the unit's clusters of hot photosites.
const SALT_HOT_CLUSTER: u32 = noise::salt("sensor.defect.hot-cluster");

/// Salt of the shot noise of a hot photosite's extra charge.
const SALT_HOT_SHOT: u32 = noise::salt("sensor.defect.hot.shot");

/// Salt of the shot noise of a leaking register site's charge.
const SALT_LEAK_SHOT: u32 = noise::salt("sensor.defect.leak.shot");

/// Side of the square of native photosites that holds at most one cluster's seed.
///
/// 32 by 32 sites: the A520's sensor holds 71 by 54 of them. A cluster's seed falls
/// at a hashed site of its square with the probability `density * 1024 * 10^-6`, which
/// stays below 0.11 up to the largest accepted density, so the count follows the
/// density without the squares showing.
const CLUSTER_TILE: u32 = 32;

/// Chance that each of the eight neighbours of a cluster's seed belongs to the cluster.
///
/// PROVISIONAL: a cluster of 1 to 9 sites, 3.8 on average, the few adjacent
/// photosites a discharge or a particle damages together.
const CLUSTER_NEIGHBOUR_CHANCE: f32 = 0.35;

/// Charge a leaking register site adds to each packet, as fractions of the full well: least and most.
///
/// PROVISIONAL: a leak per line period of 2 % (a faint line on dark ground) to 50 %
/// (a bright line everywhere) of the nominal full well at the reference temperature,
/// log-uniform over the unit's leaks.
const LEAK_FRAC: [f32; 2] = [0.02, 0.5];

/// Charge of a hot cluster's photosites at the nominal exposure, as fractions of the full well.
///
/// PROVISIONAL: from a tenth of the well (grey specks) to twice it (white specks
/// that bloom), log-uniform over the unit's clusters.
const HOT_SITE_FRAC: [f32; 2] = [0.1, 2.0];

/// Capacity of the unit's traps relative to the preset's `trap_capacity_e`: least and most.
///
/// PROVISIONAL: log-uniform over a factor of four around the set value.
const TRAP_CAPACITY_RATIO: [f32; 2] = [0.5, 2.0];

/// Time a trap takes to release its charge, in native line periods: least and most.
///
/// PROVISIONAL: log-uniform from 20 to 200 lines, about 1 % to 12 % of the A520's
/// still: slow against a line, so the charge comes back as a trail, fast against the
/// frame, so a long flat run of signal fills the trap and recovers.
const TRAP_RELEASE_LINES: [f32; 2] = [20.0, 200.0];

/// What a defect of a vertical register does to the packets that cross it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColumnKind {
    /// The register is blocked or shorted: no packet from beyond the defect gets past it.
    Blocked,
    /// A generation centre in the register adds `charge_e` electrons to every packet crossing it.
    Leaking {
        /// Electrons added per packet, at the sensor's temperature.
        charge_e: f32,
    },
    /// A trap takes up to `capacity_e` electrons of every packet and releases them slowly.
    Trap {
        /// Most electrons the trap takes from one packet.
        capacity_e: f32,
        /// Fraction of the trap's charge released into each packet that crosses it.
        release: f32,
    },
}

/// A defect in the vertical register of one column of the virtual sensor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnDefect {
    /// Column of the register.
    pub x: u32,
    /// Row of the defect; the packets of this row and of every row beyond it cross it.
    pub row: u32,
    /// What the defect does to them.
    pub kind: ColumnKind,
}

/// What a damaged photosite collects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SiteKind {
    /// The photodiode collects nothing.
    Dead,
    /// The photodiode collects `charge_e` electrons of dark charge on top of its own.
    Hot {
        /// Extra electrons over the frame's exposure, at the sensor's temperature.
        charge_e: f32,
    },
}

/// A damaged photosite of the virtual sensor, part of a cluster.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SiteDefect {
    /// Column of the photosite.
    pub x: u32,
    /// Row of the photosite.
    pub y: u32,
    /// What it collects.
    pub kind: SiteKind,
}

/// The unit's column and cluster defects on the virtual sensor, resolved from `[bend.sensor]`.
///
/// Built by [`Params::resolve`](super::Params::resolve). The defects belong to the
/// native sensor, hashed from the camera's `unit_seed`, and are drawn on the virtual
/// sensor at the same fractions of its width and height, one virtual photosite or
/// column each; see the [`sensor`](super) module header.
#[derive(Debug, Clone, PartialEq)]
pub struct Defects {
    columns: Vec<ColumnDefect>,
    sites: Vec<SiteDefect>,
    direction: Direction,
}

impl Defects {
    /// Returns the register defects, column by column, the one farthest from the register first.
    #[must_use]
    pub fn columns(&self) -> &[ColumnDefect] {
        &self.columns
    }

    /// Returns the damaged photosites, row by row.
    #[must_use]
    pub fn sites(&self) -> &[SiteDefect] {
        &self.sites
    }

    /// Resolves the section's defects for a camera at the derived sensor size.
    ///
    /// `dark_ratio` is the dark current's factor at the sensor's temperature,
    /// `exposure_ratio` the exposure time over the nominal one. `None` without any
    /// defect on the sensor.
    pub(super) fn resolve(
        bend: &SensorBend,
        camera: &Camera,
        timing: &Timing,
        dark_ratio: f64,
        exposure_ratio: f64,
    ) -> Option<Self> {
        if !bend.has_defects() {
            return None;
        }
        let sensor = &camera.sensor;
        let draw = Draw {
            grid: Grid {
                width: sensor.native_width,
                height: sensor.native_height,
                virtual_width: timing.sensor_width,
                virtual_height: timing.sensor_height,
            },
            unit: noise::stage_seed(sensor.unit_seed, super::SALT_UNIT),
        };
        let direction = camera.clocking(timing.mode).direction;
        let leak_e = sensor.full_well_e * dark_ratio;
        let capacity_e = bend.trap_capacity_e.unwrap_or(DEFAULT_TRAP_CAPACITY_E);
        let mut columns = draw.columns(bend, leak_e, capacity_e);
        // Column by column, each register's defects from the farthest from the
        // register to the nearest, the order a packet from the far edge meets them.
        let rows = draw.grid.virtual_height;
        columns.sort_by_key(|defect| {
            let distance = match direction {
                Direction::TopDown => defect.row,
                Direction::BottomUp => rows - 1 - defect.row,
            };
            (defect.x, std::cmp::Reverse(distance))
        });
        let hot_e = sensor.full_well_e * exposure_ratio * dark_ratio;
        let mut sites = draw.sites(bend, hot_e);
        sites.sort_by_key(|site| (site.y, site.x));
        // Where two clusters overlap, the site keeps the first of them in this order.
        sites.dedup_by_key(|site| (site.y, site.x));
        (!columns.is_empty() || !sites.is_empty()).then_some(Self {
            columns,
            sites,
            direction,
        })
    }

    /// Applies the damaged photosites to the charge before the well limit; returns whether one spills.
    ///
    /// A dead photosite holds nothing; a hot one gains its charge with that charge's
    /// shot noise, drawn from `frame_seed`.
    pub(super) fn apply_sites(
        &self,
        plane: &mut Plane<f32>,
        frame_seed: u64,
        spill_level: f32,
    ) -> bool {
        let mut spills = false;
        for site in &self.sites {
            let charge = &mut plane.row_mut(site.y)[site.x as usize];
            match site.kind {
                SiteKind::Dead => *charge = 0.0,
                SiteKind::Hot { charge_e } => {
                    let noise = noise::gauss(site.x, site.y, SALT_HOT_SHOT, frame_seed);
                    *charge += charge_e.sqrt().mul_add(noise, charge_e).max(0.0);
                    spills |= *charge > spill_level;
                }
            }
        }
        spills
    }

    /// Transfers every defective column's packets past its register defects, in place.
    ///
    /// The packets of the defect's row and of every row beyond it, away from the
    /// horizontal register, cross it in that order. A blocked register empties them; a
    /// leak adds its charge with that charge's shot noise, drawn from `frame_seed`; a
    /// trap, empty at the start of the frame, takes from each packet what it holds up
    /// to its capacity and then releases its fraction of all it holds into the same
    /// packet, so its charge returns behind a bright run as a trail.
    pub(super) fn apply_registers(&self, plane: &mut Plane<f32>, frame_seed: u64) {
        let height = plane.height();
        for defect in &self.columns {
            let x = defect.x as usize;
            let rows = beyond(self.direction, defect.row, height);
            match defect.kind {
                ColumnKind::Blocked => {
                    for y in rows {
                        plane.row_mut(y)[x] = 0.0;
                    }
                }
                ColumnKind::Leaking { charge_e } => {
                    for y in rows {
                        let noise = noise::gauss(defect.x, y, SALT_LEAK_SHOT, frame_seed);
                        plane.row_mut(y)[x] += charge_e.sqrt().mul_add(noise, charge_e).max(0.0);
                    }
                }
                ColumnKind::Trap {
                    capacity_e,
                    release,
                } => {
                    let mut held = 0.0f32;
                    for y in rows {
                        let packet = &mut plane.row_mut(y)[x];
                        let taken = packet.min(capacity_e);
                        held += taken;
                        let released = held * release;
                        held -= released;
                        *packet += released - taken;
                    }
                }
            }
        }
    }
}

/// Returns the rows from `row` to the far edge, away from the register, in the order they cross `row`.
///
/// With a top-down readout the horizontal register lies beside row 0, so the rows
/// below `row` cross it, nearest first; with a bottom-up readout the rows above it.
fn beyond(direction: Direction, row: u32, height: u32) -> impl Iterator<Item = u32> {
    let count = match direction {
        Direction::TopDown => height.saturating_sub(row),
        Direction::BottomUp => row + 1,
    };
    (0..count).map(move |i| match direction {
        Direction::TopDown => row + i,
        Direction::BottomUp => row - i,
    })
}

/// A trap's capacity when the preset does not set one, in electrons.
///
/// PROVISIONAL: 500 electrons, 4 % of reference white's charge at the nominal
/// exposure: the shadows below it lose everything crossing a trap, the mid-tones a
/// few per cent.
pub(crate) const DEFAULT_TRAP_CAPACITY_E: f64 = 500.0;

/// The eight neighbours of a site and the site itself, as column and row offsets.
const NEIGHBOURHOOD: [(i32, i32); 9] = [
    (0, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// The hashes that place the unit's defects on its native sensor.
#[derive(Debug, Clone, Copy)]
struct Draw {
    grid: Grid,
    /// Seed of the unit's fixed pattern.
    unit: u64,
}

impl Draw {
    /// Returns the register defects of `bend`'s three column densities, in no order.
    ///
    /// Every native column hosts a defect of each kind with the chance `density *
    /// native_height * 10^-6`, at a hashed row; `leak_e` is a leak's charge at the full
    /// fraction, `capacity_e` the traps' capacity before their spread.
    fn columns(self, bend: &SensorBend, leak_e: f64, capacity_e: f64) -> Vec<ColumnDefect> {
        let grid = self.grid;
        // Native lines per virtual row: a trap's release time keeps its share of the frame.
        let lines_per_row = f64::from(grid.height) / f64::from(grid.virtual_height);
        let mut columns = Vec::new();
        for (salt, density) in [
            (SALT_BLOCKED, bend.dead_columns_per_mpix),
            (SALT_LEAKING, bend.hot_columns_per_mpix),
            (SALT_TRAP, bend.trap_columns_per_mpix),
        ] {
            let chance = (density * 1e-6 * f64::from(grid.height)) as f32;
            if chance <= 0.0 {
                continue;
            }
            let hash = |x: u32, k: u32| noise::unit(x, k, salt, self.unit);
            for x in (0..grid.width).filter(|&x| hash(x, 0) < chance) {
                let row = ((hash(x, 1) * grid.height as f32) as u32).min(grid.height - 1);
                let kind = match salt {
                    SALT_BLOCKED => ColumnKind::Blocked,
                    SALT_LEAKING => ColumnKind::Leaking {
                        charge_e: log_uniform(LEAK_FRAC, hash(x, 2)) * leak_e as f32,
                    },
                    _ => {
                        let release_lines = f64::from(log_uniform(TRAP_RELEASE_LINES, hash(x, 3)));
                        ColumnKind::Trap {
                            capacity_e: log_uniform(TRAP_CAPACITY_RATIO, hash(x, 2))
                                * capacity_e as f32,
                            release: (1.0 - math::exp(-lines_per_row / release_lines)) as f32,
                        }
                    }
                };
                columns.push(ColumnDefect {
                    x: grid.column(x),
                    row: grid.row(row),
                    kind,
                });
            }
        }
        columns
    }

    /// Returns the photosites of `bend`'s dead and hot clusters, dead first, in no order.
    ///
    /// Every square of [`CLUSTER_TILE`] native sites seeds a cluster of each kind with
    /// the chance `density * CLUSTER_TILE^2 * 10^-6`, at a hashed site; its neighbours on
    /// the virtual sensor join it by [`CLUSTER_NEIGHBOUR_CHANCE`]. `hot_e` is a hot
    /// site's charge at the full fraction.
    fn sites(self, bend: &SensorBend, hot_e: f64) -> Vec<SiteDefect> {
        let grid = self.grid;
        let tiles_across = grid.width.div_ceil(CLUSTER_TILE);
        let mut sites = Vec::new();
        for (salt, density, hot) in [
            (SALT_DEAD_CLUSTER, bend.dead_clusters_per_mpix, false),
            (SALT_HOT_CLUSTER, bend.hot_clusters_per_mpix, true),
        ] {
            let chance = (density * 1e-6 * f64::from(CLUSTER_TILE * CLUSTER_TILE)) as f32;
            if chance <= 0.0 {
                continue;
            }
            let tiles = tiles_across * grid.height.div_ceil(CLUSTER_TILE);
            let hash = |tile: u32, k: u32| noise::unit(tile, k, salt, self.unit);
            for tile in (0..tiles).filter(|&tile| hash(tile, 0) < chance) {
                let offset = |k| (hash(tile, k) * CLUSTER_TILE as f32) as u32;
                let seed_x = (tile % tiles_across) * CLUSTER_TILE + offset(1);
                let seed_y = (tile / tiles_across) * CLUSTER_TILE + offset(2);
                if seed_x >= grid.width || seed_y >= grid.height {
                    continue;
                }
                let kind = if hot {
                    let level = log_uniform(HOT_SITE_FRAC, hash(tile, 3));
                    SiteKind::Hot {
                        charge_e: level * hot_e as f32,
                    }
                } else {
                    SiteKind::Dead
                };
                let (cx, cy) = (grid.column(seed_x), grid.row(seed_y));
                for (k, (dx, dy)) in (4..).zip(NEIGHBOURHOOD) {
                    let member = (dx, dy) == (0, 0) || hash(tile, k) < CLUSTER_NEIGHBOUR_CHANCE;
                    let (x, y) = (cx.checked_add_signed(dx), cy.checked_add_signed(dy));
                    if let (true, Some(x), Some(y)) = (member, x, y)
                        && x < grid.virtual_width
                        && y < grid.virtual_height
                    {
                        sites.push(SiteDefect { x, y, kind });
                    }
                }
            }
        }
        sites
    }
}

/// The native sensor and the virtual one it is drawn on.
#[derive(Debug, Clone, Copy)]
struct Grid {
    width: u32,
    height: u32,
    virtual_width: u32,
    virtual_height: u32,
}

impl Grid {
    /// Returns the virtual column whose span holds the centre of native column `x`.
    fn column(self, x: u32) -> u32 {
        scale(x, self.width, self.virtual_width)
    }

    /// Returns the virtual row whose span holds the centre of native row `y`.
    fn row(self, y: u32) -> u32 {
        scale(y, self.height, self.virtual_height)
    }
}

/// Returns `floor((i + 1/2) * to / from)`, the sample of `to` that holds the centre of sample `i` of `from`.
fn scale(i: u32, from: u32, to: u32) -> u32 {
    let scaled = (2 * u64::from(i) + 1) * u64::from(to) / (2 * u64::from(from));
    (scaled as u32).min(to.saturating_sub(1))
}

/// Returns the value at `u` in `[0, 1)` of a log-uniform draw over `[low, high]`.
fn log_uniform([low, high]: [f32; 2], u: f32) -> f32 {
    low * math::powf(high / low, u)
}
