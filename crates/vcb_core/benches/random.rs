//! Timings of the roller: building the range table, rolling a camera, a family, a section.
//!
//! A roll is a handful of draws and a preset built in memory, without a render; these
//! benches show that a gallery of rolled candidates (stage 23d) or a dice on every
//! panel (stage 23c) costs nothing beside the renders. Each roll takes a new seed per
//! iteration, so no draw is cached.
//!
//! Run with `cargo bench -p vcb_core --bench random`.

use std::fs;
use std::path::Path;

use divan::Bencher;
use vcb_core::random::{self, Band, Family, Ranges, Scope, Section};
use vcb_core::{Camera, Preset};

fn main() {
    divan::main();
}

/// Severity bands benchmarked, as the command line names them.
const BANDS: [&str; 3] = ["gentle", "broken", "wrecked"];

fn camera() -> Camera {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cameras/a520.toml");
    toml::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The range table for the A520.
#[divan::bench]
fn ranges(bencher: Bencher<'_, '_>) {
    let camera = camera();
    bencher.bench_local(|| Ranges::new(&camera));
}

/// A whole new camera: archetype, sections, name and description.
#[divan::bench(args = BANDS)]
fn roll(bencher: Bencher<'_, '_>, band: &str) {
    let camera = camera();
    let band: Band = band.parse().unwrap();
    let mut seed = 0;
    bencher.bench_local(|| {
        seed += 1;
        random::roll(&camera, seed, Scope::All, band)
    });
}

/// The memory family re-rolled in a broken camera.
#[divan::bench]
fn roll_family(bencher: Bencher<'_, '_>) {
    let camera = camera();
    let base = random::roll(&camera, 1, Scope::All, Band::Broken);
    let mut seed = 0;
    bencher.bench_local(|| {
        seed += 1;
        random::roll_family(&base, &camera, Family::Memory, Band::Broken, seed)
    });
}

/// One section re-rolled in an unbent camera, as a panel's dice does.
#[divan::bench(args = ["bus", "afe", "memory", "processor"])]
fn roll_section(bencher: Bencher<'_, '_>, section: &str) {
    let camera = camera();
    let section: Section = section.parse().unwrap();
    let base = Preset::new("a520");
    let mut seed = 0;
    bencher.bench_local(|| {
        seed += 1;
        random::roll_section(&base, &camera, section, Band::Broken, seed)
    });
}
