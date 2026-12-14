//! Column and cluster defects of a damaged CCD, `[bend.sensor]`: blocked registers stay
//! dark to the far edge, leaks brighten, traps eat the shadows and trail, clusters die or
//! glow, all fixed to the unit and at the same places at every sensor size.

#![cfg(all(feature = "serde", feature = "test-util"))]

use vcb_core::preset::{Mode, Resolution, SensorBend};
use vcb_core::sensor::{self, Charge, ColumnKind, Defects, SiteKind};
use vcb_core::{Camera, Preset, Scene, Simulator, Timing};

const WIDTH: u32 = 400;
const HEIGHT: u32 = 300;

fn camera() -> Camera {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cameras/a520.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The camera without its fixed pattern, so a defect is the only difference between columns.
fn quiet_camera() -> Camera {
    let mut camera = camera();
    let sensor = &mut camera.sensor;
    sensor.prnu = 0.0;
    sensor.dsnu_e = 0.0;
    sensor.dark_nonuniformity = 0.0;
    sensor.hot_pixels_per_mpix = 0.0;
    camera
}

/// A match-input still with `bend` as its `[bend.sensor]`.
fn damaged(bend: SensorBend) -> Preset {
    let mut preset = Preset::new("a520");
    preset.seed = 3;
    preset.readout.resolution = Resolution::MatchInput;
    preset.bend.sensor = Some(bend);
    preset
}

fn params(camera: &Camera, preset: &Preset, width: u32, height: u32) -> sensor::Params {
    let timing = Timing::derive(camera, preset, width, height).unwrap();
    sensor::Params::resolve(camera, preset, &timing).unwrap()
}

fn defects(camera: &Camera, preset: &Preset, width: u32, height: u32) -> Defects {
    params(camera, preset, width, height)
        .defects
        .expect("the section's densities put defects on the sensor")
}

/// A prepared scene of `level` times reference white in every channel.
fn flat(level: f32) -> Scene {
    let mut scene = Scene::new(WIDTH, HEIGHT);
    for plane in scene.planes_mut() {
        plane.data_mut().fill(level);
    }
    scene
}

/// The charge `params` collects from `scene` in frame `index`.
fn expose(params: &sensor::Params, scene: &Scene, index: u64) -> Charge {
    let mut charge = Charge::new(scene.width(), scene.height());
    sensor::expose(
        params,
        &mut sensor::State::default(),
        scene,
        index,
        &mut charge,
    );
    charge
}

/// The mean charge of column `x` over `rows`.
fn column_mean(charge: &Charge, x: u32, rows: std::ops::Range<u32>) -> f64 {
    let count = rows.len() as f64;
    rows.map(|y| f64::from(charge.plane().get(x, y)))
        .sum::<f64>()
        / count
}

/// The mean of the same-colour columns two to each side of `x` over `rows`.
fn neighbours_mean(charge: &Charge, x: u32, rows: std::ops::Range<u32>) -> f64 {
    let columns: Vec<u32> = [x.wrapping_sub(2), x + 2]
        .into_iter()
        .filter(|&c| c < charge.plane().width())
        .collect();
    columns
        .iter()
        .map(|&c| column_mean(charge, c, rows.clone()))
        .sum::<f64>()
        / columns.len() as f64
}

/// The columns that carry exactly one register defect, with it.
fn lone_columns(defects: &Defects) -> Vec<(u32, u32, ColumnKind)> {
    let columns = defects.columns();
    columns
        .iter()
        .filter(|d| {
            columns.iter().filter(|o| o.x.abs_diff(d.x) <= 2).count() == 1
                && d.x >= 2
                && d.x + 2 < WIDTH
        })
        .map(|d| (d.x, d.row, d.kind))
        .collect()
}

#[test]
fn a_blocked_register_is_dark_from_the_defect_to_the_far_edge_whatever_the_light() {
    let camera = quiet_camera();
    let preset = damaged(SensorBend {
        dead_columns_per_mpix: 3.0,
        ..SensorBend::default()
    });
    let defects = defects(&camera, &preset, WIDTH, HEIGHT);
    let params = params(&camera, &preset, WIDTH, HEIGHT);
    let lone = lone_columns(&defects);
    assert!(lone.len() >= 3, "only {} lone blocked columns", lone.len());
    // A mid-grey scene, reference white, and four times overexposed, past the well.
    for level in [0.18, 1.0, 4.0] {
        let charge = expose(&params, &flat(level), 0);
        for &(x, row, kind) in &lone {
            assert_eq!(kind, ColumnKind::Blocked);
            for y in row..HEIGHT {
                assert_eq!(
                    charge.plane().get(x, y),
                    0.0,
                    "column {x} below its block at row {row}, row {y}, at {level} of white"
                );
            }
            if row > 0 {
                let ahead = column_mean(&charge, x, 0..row);
                let beside = neighbours_mean(&charge, x, 0..row);
                assert!(
                    (ahead / beside - 1.0).abs() < 0.05,
                    "column {x} above its block at row {row}: {ahead:.0} e beside {beside:.0} e"
                );
            }
        }
    }
}

#[test]
fn a_leaking_register_site_brightens_its_column_beyond_it_by_its_charge() {
    let camera = quiet_camera();
    let preset = damaged(SensorBend {
        hot_columns_per_mpix: 3.0,
        ..SensorBend::default()
    });
    let defects = defects(&camera, &preset, WIDTH, HEIGHT);
    let params = params(&camera, &preset, WIDTH, HEIGHT);
    let charge = expose(&params, &flat(0.02), 0);
    let lone = lone_columns(&defects);
    assert!(lone.len() >= 3, "only {} lone leaking columns", lone.len());
    for (x, row, kind) in lone {
        let ColumnKind::Leaking { charge_e } = kind else {
            panic!("a leak density made {kind:?}");
        };
        if row + 10 < HEIGHT {
            let beyond = column_mean(&charge, x, row..HEIGHT);
            let beside = neighbours_mean(&charge, x, row..HEIGHT);
            let added = beyond - beside;
            assert!(
                (added / f64::from(charge_e) - 1.0).abs() < 0.1,
                "column {x} from row {row}: {added:.0} e more where the leak adds {charge_e:.0} e"
            );
        }
        if row > 10 {
            let ahead = column_mean(&charge, x, 0..row);
            let beside = neighbours_mean(&charge, x, 0..row);
            assert!(
                (ahead / beside - 1.0).abs() < 0.05,
                "column {x} above its leak: {ahead:.0} e beside {beside:.0} e"
            );
        }
    }
}

#[test]
fn a_trap_eats_the_shadows_spares_the_highlights_and_trails_behind_a_bright_run() {
    let camera = quiet_camera();
    let preset = damaged(SensorBend {
        trap_columns_per_mpix: 3.0,
        trap_capacity_e: Some(300.0),
        ..SensorBend::default()
    });
    let defects = defects(&camera, &preset, WIDTH, HEIGHT);
    let params = params(&camera, &preset, WIDTH, HEIGHT);
    // Shadows of about 125 electrons, below every trap's capacity; reference white's 12,460.
    let shadows = expose(&params, &flat(0.01), 0);
    let highlights = expose(&params, &flat(1.0), 0);
    let lone: Vec<_> = lone_columns(&defects)
        .into_iter()
        .filter(|&(_, row, _)| row + 20 < HEIGHT)
        .collect();
    assert!(lone.len() >= 3, "only {} lone traps", lone.len());
    for &(x, row, kind) in &lone {
        let ColumnKind::Trap { release, .. } = kind else {
            panic!("a trap density made {kind:?}");
        };
        // The trap fills over its release time, in rows; the loss is largest there.
        let span = row..(row + (1.0 / release).ceil() as u32).min(HEIGHT);
        let loss = |charge: &Charge| {
            1.0 - column_mean(charge, x, span.clone()) / neighbours_mean(charge, x, span.clone())
        };
        let (dark, bright) = (loss(&shadows), loss(&highlights));
        assert!(
            dark > 0.4,
            "trap at ({x}, {row}) takes only {dark:.2} of the shadows"
        );
        assert!(
            bright < 0.04,
            "trap at ({x}, {row}) takes {bright:.3} of the highlights"
        );
    }

    // A bright band across the frame, deep shadow below: the trap gives its charge back
    // below the band's edge.
    let mut scene = flat(0.002);
    for plane in scene.planes_mut() {
        for y in 0..HEIGHT / 2 {
            plane.row_mut(y).fill(1.0);
        }
    }
    let charge = expose(&params, &scene, 0);
    let below = HEIGHT / 2..HEIGHT;
    let trails = lone
        .iter()
        .filter(|&&(_, row, _)| row + 10 < HEIGHT / 2)
        .map(|&(x, _, _)| {
            let rows = below.len() as f64;
            rows * (column_mean(&charge, x, below.clone())
                - neighbours_mean(&charge, x, below.clone()))
        })
        .collect::<Vec<_>>();
    assert!(!trails.is_empty(), "no trap above the band's edge");
    for trail in trails {
        assert!(
            trail > 200.0,
            "a trap's trail below the band adds only {trail:.0} e"
        );
    }
}

#[test]
fn clusters_are_adjacent_photosites_dead_or_hot_together() {
    let camera = quiet_camera();
    let preset = damaged(SensorBend {
        dead_clusters_per_mpix: 10.0,
        hot_clusters_per_mpix: 10.0,
        ..SensorBend::default()
    });
    let defects = defects(&camera, &preset, WIDTH, HEIGHT);
    let sites = defects.sites();
    let dead = sites.iter().filter(|s| s.kind == SiteKind::Dead).count();
    let hot = sites.len() - dead;
    // About 39 clusters of each kind on the native sensor, 3.8 sites each.
    assert!(
        (60..300).contains(&dead) && (60..300).contains(&hot),
        "{dead} dead and {hot} hot sites"
    );
    // Every site has a neighbour of its kind, or is a cluster of one.
    let lonely = sites
        .iter()
        .filter(|s| {
            !sites.iter().any(|o| {
                o != *s && o.kind == s.kind && o.x.abs_diff(s.x) <= 1 && o.y.abs_diff(s.y) <= 1
            })
        })
        .count();
    assert!(
        lonely * 4 < sites.len(),
        "{lonely} of {} sites stand alone",
        sites.len()
    );
    let params = params(&camera, &preset, WIDTH, HEIGHT);
    let charge = expose(&params, &flat(0.18), 0);
    let grey = 0.18 * f64::from(params.white_e());
    for site in sites {
        let e = f64::from(charge.plane().get(site.x, site.y));
        match site.kind {
            SiteKind::Dead => assert_eq!(e, 0.0, "dead site ({}, {})", site.x, site.y),
            SiteKind::Hot { charge_e } => assert!(
                e > grey + 0.5 * f64::from(charge_e).min(f64::from(params.well_e()) - grey),
                "hot site ({}, {}) holds {e:.0} e, with {charge_e:.0} e to add to {grey:.0} e",
                site.x,
                site.y
            ),
        }
    }
}

#[test]
fn the_unit_keeps_its_defects_across_frames_seeds_and_densities() {
    let camera = quiet_camera();
    let bend = SensorBend {
        dead_columns_per_mpix: 2.0,
        hot_columns_per_mpix: 2.0,
        trap_columns_per_mpix: 2.0,
        dead_clusters_per_mpix: 5.0,
        hot_clusters_per_mpix: 5.0,
        ..SensorBend::default()
    };
    let preset = damaged(bend);
    let first = defects(&camera, &preset, WIDTH, HEIGHT);

    // Another preset seed and another frame: the same sites, the same strengths.
    let mut reseeded = preset.clone();
    reseeded.seed = 99;
    assert_eq!(defects(&camera, &reseeded, WIDTH, HEIGHT), first);
    let params = params(&camera, &preset, WIDTH, HEIGHT);
    let scene = flat(0.18);
    let (frame0, frame7) = (expose(&params, &scene, 0), expose(&params, &scene, 7));
    // A dead photodiode collects nothing; a register defect in its column may still
    // fill or empty its packet on the way out.
    let clear_column = |x: u32| first.columns().iter().all(|d| d.x != x);
    let dead: Vec<_> = first
        .sites()
        .iter()
        .filter(|s| s.kind == SiteKind::Dead && clear_column(s.x))
        .collect();
    assert!(
        dead.len() > 3,
        "only {} dead sites in clear columns",
        dead.len()
    );
    for site in dead {
        assert_eq!(frame0.plane().get(site.x, site.y), 0.0);
        assert_eq!(frame7.plane().get(site.x, site.y), 0.0);
    }

    // More damage keeps the old defects and adds to them.
    let worse = damaged(SensorBend {
        dead_columns_per_mpix: 4.0,
        dead_clusters_per_mpix: 10.0,
        ..bend
    });
    let worse = defects(&camera, &worse, WIDTH, HEIGHT);
    for defect in first.columns() {
        assert!(
            worse.columns().contains(defect),
            "{defect:?} lost to more damage"
        );
    }
    assert!(worse.columns().len() > first.columns().len());

    // Another unit of the same model has its own defects.
    let mut other = camera.clone();
    other.sensor.unit_seed += 1;
    assert_ne!(defects(&other, &preset, WIDTH, HEIGHT), first);
}

#[test]
fn the_defects_sit_at_the_same_fractions_of_the_frame_at_every_sensor_size() {
    let camera = quiet_camera();
    let preset = damaged(SensorBend {
        dead_columns_per_mpix: 2.0,
        hot_columns_per_mpix: 2.0,
        trap_columns_per_mpix: 2.0,
        ..SensorBend::default()
    });
    let large = defects(&camera, &preset, 1200, 900);
    let small = defects(&camera, &preset, 300, 226);
    assert_eq!(large.columns().len(), small.columns().len());
    assert!(large.columns().len() > 10);
    let near = |a: u32, from: u32, b: u32, to: u32| {
        (f64::from(a) / f64::from(from) - f64::from(b) / f64::from(to)).abs() <= 1.0 / f64::from(to)
    };
    for defect in small.columns() {
        assert!(
            large
                .columns()
                .iter()
                .any(|l| near(l.x, 1200, defect.x, 300)
                    && near(l.row, 900, defect.row, 226)
                    && std::mem::discriminant(&l.kind) == std::mem::discriminant(&defect.kind)),
            "{defect:?} at 300 px has no counterpart at 1200 px"
        );
    }
}

#[test]
fn the_column_defects_stay_columns_in_the_line_skipped_movie_readout() {
    let camera = quiet_camera();
    let mut preset = damaged(SensorBend {
        dead_columns_per_mpix: 3.0,
        ..SensorBend::default()
    });
    preset.readout.mode = Mode::Movie;
    let (width, height) = (WIDTH, HEIGHT);
    let defects = defects(&camera, &preset, width, height);
    let mut sim = Simulator::builder((camera.clone(), preset))
        .input_size(width, height)
        .build()
        .unwrap();
    let scene = Scene::from_srgb8(width, height, &vec![200; (WIDTH * HEIGHT * 3) as usize]);
    sim.frame(&scene, 0);
    let codes = sim.codes();
    let layout = codes.layout();
    assert!(layout.line_skip() > 1, "the movie readout skips lines");
    let line_len = layout.line_len() as usize;
    let ob = layout.ob_cols() as usize;
    let black = f64::from(camera.adc.black_level);
    for defect in lone_columns(&defects) {
        let (x, row, _) = defect;
        let (mut beyond, mut ahead) = (Vec::new(), Vec::new());
        for line in 0..layout.rows() {
            let code = f64::from(codes.words()[line as usize * line_len + ob + x as usize]);
            if layout.row_map()[line as usize] >= row {
                beyond.push(code);
            } else {
                ahead.push(code);
            }
        }
        let mean = |codes: &[f64]| codes.iter().sum::<f64>() / codes.len().max(1) as f64;
        if !beyond.is_empty() {
            assert!(
                mean(&beyond) - black < 8.0,
                "column {x} from row {row} reads {:.1} codes, black is {black}",
                mean(&beyond)
            );
        }
        if !ahead.is_empty() {
            assert!(
                mean(&ahead) - black > 300.0,
                "column {x} above row {row} reads {:.1} codes",
                mean(&ahead)
            );
        }
    }
}

#[test]
fn heat_brightens_the_leaks_and_the_hot_clusters_with_the_dark_current() {
    let camera = quiet_camera();
    let bend = SensorBend {
        hot_columns_per_mpix: 2.0,
        hot_clusters_per_mpix: 5.0,
        ..SensorBend::default()
    };
    let room = defects(&camera, &damaged(bend), WIDTH, HEIGHT);
    let warm_bend = SensorBend {
        temperature_c: Some(camera.sensor.reference_temp_c + camera.sensor.dark_doubling_c),
        ..bend
    };
    let warm = defects(&camera, &damaged(warm_bend), WIDTH, HEIGHT);
    let charges = |defects: &Defects| -> Vec<f32> {
        defects
            .columns()
            .iter()
            .filter_map(|d| match d.kind {
                ColumnKind::Leaking { charge_e } => Some(charge_e),
                _ => None,
            })
            .chain(defects.sites().iter().filter_map(|s| match s.kind {
                SiteKind::Hot { charge_e } => Some(charge_e),
                SiteKind::Dead => None,
            }))
            .collect()
    };
    let (room, warm) = (charges(&room), charges(&warm));
    assert_eq!(room.len(), warm.len());
    assert!(room.len() > 3, "only {} hot defects", room.len());
    for (cool, hot) in room.iter().zip(&warm) {
        assert!(
            (hot / cool - 2.0).abs() < 1e-3,
            "one doubling of the dark current took {cool} e to {hot} e"
        );
    }
}
