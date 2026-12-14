//! Job coalescing on the worker, stale-reply rejection, the preview reduction, the
//! real renderer's answers, and the running simulators behind them.

use std::path::Path;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use vcb_app::presets;
use vcb_app::render::{self, Generations, Job, Output, PREVIEW_LONG_EDGE, Renderer, Worker};
use vcb_core::afe::{Inject, Wave};
use vcb_core::bus::Target;
use vcb_core::preset::{AfeBend, Mode, Resolution, SensorOverride};
use vcb_core::scene::Channel;
use vcb_core::{Preset, Reconfigured, Scene, Simulator};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// A job for the shipped high-pass bend at match-input resolution on a gradient.
fn hpf_job(preview: bool) -> Job {
    let camera = presets::load_camera(&root().join("cameras"), "a520").expect("camera");
    let mut preset = presets::load_preset(&root().join("presets/a520-hpf.toml")).expect("preset");
    preset.readout.resolution = Resolution::MatchInput;
    let (width, height) = (800, 600);
    let rgb: Vec<u8> = (0..width * height)
        .flat_map(|i| {
            let x = (i % width * 255 / width) as u8;
            [x, 128, 255 - x]
        })
        .collect();
    Job {
        generation: 3,
        scene: Arc::new(Scene::from_srgb8(width, height, &rgb)),
        camera: Arc::new(camera),
        preset,
        preview,
        power_cycle: 0,
        time_s: 0.0,
    }
}

#[test]
fn the_renderer_answers_previews_reduced_and_full_renders_at_size() {
    let mut renderer = Renderer::default();
    let preview = renderer.render(&hpf_job(true));
    assert_eq!((preview.generation, preview.preview), (3, true));
    let output = preview.outcome.expect("the preview renders");
    assert_eq!(
        (output.frame.width(), output.frame.height()),
        (PREVIEW_LONG_EDGE, 540)
    );
    assert_eq!(
        output.image.size,
        [720, 540],
        "the texture matches the frame"
    );

    let full = renderer.render(&hpf_job(false));
    let output = full.outcome.expect("the full render renders");
    assert_eq!((output.frame.width(), output.frame.height()), (800, 600));
    assert_eq!(output.sensor, [800, 600]);
}

#[test]
fn an_invalid_preset_is_an_error_reply() {
    let mut job = hpf_job(false);
    if let Some(bus) = job.preset.bend.bus.as_mut() {
        bus.target = Target::Pin(2);
    }
    let reply = Renderer::default().render(&job);
    let message = reply.outcome.expect_err("D2 is not on the target selector");
    assert!(message.contains("target"), "{message}");
}

/// Waits for `count` replies from `worker`, failing after a few seconds.
fn replies<J: Send + 'static>(worker: &Worker<J, u64>, count: usize) -> Vec<u64> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut out = Vec::new();
    while out.len() < count {
        assert!(Instant::now() < deadline, "worker answered only {out:?}");
        match worker.poll() {
            Some(reply) => out.push(reply),
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    out
}

#[test]
fn the_worker_skips_to_the_newest_job_after_a_burst() {
    let (started, started_rx) = mpsc::channel::<u64>();
    let (release, gate) = mpsc::channel::<()>();
    let worker = Worker::spawn(
        "fake-render",
        move |generation: u64| {
            started.send(generation).expect("the test listens");
            if generation == 1 {
                gate.recv().expect("the test releases the first job");
            }
            generation
        },
        || {},
    )
    .expect("thread starts");

    assert!(worker.submit(1));
    assert_eq!(
        started_rx.recv_timeout(Duration::from_secs(5)),
        Ok(1),
        "the first job starts at once"
    );
    for generation in 2..=5 {
        assert!(worker.submit(generation));
    }
    release.send(()).expect("worker waits");

    assert_eq!(replies(&worker, 2), vec![1, 5], "jobs 2 to 4 are skipped");
    let rendered: Vec<u64> = started_rx.try_iter().collect();
    assert_eq!(rendered, vec![5], "only the newest queued job is rendered");
}

#[test]
fn replies_older_than_the_frame_on_screen_are_dropped() {
    let mut generations = Generations::default();
    let ids: Vec<u64> = (0..5).map(|_| generations.issue()).collect();
    assert_eq!(ids, vec![1, 2, 3, 4, 5]);
    assert!(generations.is_pending());

    assert!(
        generations.accept(2),
        "an older reply is still the best view during a drag"
    );
    assert!(generations.accept(5));
    assert!(
        !generations.accept(3),
        "a reply older than the frame on screen is stale"
    );
    assert!(!generations.accept(5), "the same reply twice is stale");
    assert!(generations.is_latest(5));
    assert!(!generations.is_pending());
}

#[test]
fn a_new_scene_makes_every_earlier_job_stale() {
    let mut generations = Generations::default();
    let before = generations.issue();
    generations.invalidate();
    let after = generations.issue();
    assert!(
        !generations.accept(before),
        "a render of the previous scene is never shown"
    );
    assert!(generations.accept(after));
}

#[test]
fn previews_are_needed_unless_they_would_equal_the_full_render() {
    let large = Scene::new(1600, 1200);
    let small = Scene::new(640, 480);
    let native = Preset::new("a520");
    let mut matched = Preset::new("a520");
    matched.readout.resolution = Resolution::MatchInput;
    assert!(render::needs_preview(&native, &small));
    assert!(render::needs_preview(&matched, &large));
    assert!(!render::needs_preview(&matched, &small));
    assert_eq!(
        render::preview_preset(&native).readout.resolution,
        Resolution::MatchInput
    );
}

#[test]
fn a_long_edge_within_the_preview_makes_the_full_render_the_preview() {
    let large = Scene::new(1600, 1200);
    let small = Scene::new(640, 480);
    let mut matched = Preset::new("a520");
    matched.readout.resolution = Resolution::MatchInput;
    for (edge, needed) in [
        (400, false),
        (PREVIEW_LONG_EDGE, false),
        (PREVIEW_LONG_EDGE + 2, true),
        (1600, true),
    ] {
        matched.readout.long_edge = Some(edge);
        assert_eq!(
            render::needs_preview(&matched, &large),
            needed,
            "a {edge} px long edge on a 1600 px scene"
        );
        assert!(
            !render::needs_preview(&matched, &small),
            "a small scene needs none at {edge} px"
        );
        assert_eq!(
            render::preview_preset(&matched).readout.long_edge,
            Some(edge),
            "the preview keeps the limit"
        );
    }
}

#[test]
fn the_renderer_sizes_full_renders_and_previews_by_the_long_edge() {
    let mut renderer = Renderer::default();
    let mut job = hpf_job(false);
    job.preset.readout.long_edge = Some(400);
    let full = render_ok(&mut renderer, &job);
    assert_eq!((full.frame.width(), full.frame.height()), (400, 300));
    assert_eq!(full.sensor, [400, 300]);
    assert_eq!(full.image.size, [400, 300]);

    // A preview that runs anyway, as in a video's play-through, renders at the preset's size.
    let mut preview = job.clone();
    preview.preview = true;
    let played = render_ok(&mut renderer, &preview);
    assert_eq!(played.sensor, [400, 300]);

    // A limit beyond the preview leaves the preview at its own size.
    job.preset.readout.long_edge = Some(1600);
    preview.preset.readout.long_edge = Some(1600);
    let reduced = render_ok(&mut renderer, &preview);
    assert_eq!(reduced.sensor, [PREVIEW_LONG_EDGE, 540]);
    let unreached = render_ok(&mut renderer, &job);
    assert_eq!(
        unreached.sensor,
        [800, 600],
        "an 800 px scene does not reach a 1600 px limit"
    );
    assert_eq!(
        unreached.reconfigured,
        Reconfigured::Rebuilt,
        "the sensor grew back from 400 px"
    );

    job.preset.readout.long_edge = Some(1200);
    let same = render_ok(&mut renderer, &job);
    assert!(
        same.reconfigured.state_kept(),
        "a limit the scene does not reach keeps the camera running: {}",
        same.reconfigured
    );
    job.preset.readout.long_edge = Some(320);
    let smaller = render_ok(&mut renderer, &job);
    assert_eq!(smaller.sensor, [320, 240]);
    assert_eq!(
        (smaller.reconfigured, smaller.index),
        (Reconfigured::Rebuilt, 0),
        "a smaller sensor powers the camera on afresh"
    );
}

#[test]
fn reduction_crops_to_the_aspect_and_limits_the_long_edge() {
    let scene = Scene::new(3000, 1500);
    let reduced = render::reduce(&scene, 4.0 / 3.0, PREVIEW_LONG_EDGE);
    assert_eq!(
        (reduced.width(), reduced.height()),
        (PREVIEW_LONG_EDGE, 540),
        "a 2:1 scene is cropped to 4:3, then shrunk"
    );
    let small = render::reduce(&Scene::new(400, 300), 4.0 / 3.0, PREVIEW_LONG_EDGE);
    assert_eq!(
        (small.width(), small.height()),
        (400, 300),
        "a small scene is not enlarged"
    );
}

#[test]
fn reduction_averages_light_over_each_footprint() {
    // Columns alternate 0 and 1: halving the width averages each pair to 0.5,
    // and a non-integer step keeps the mean.
    let (width, height) = (1440, 1080);
    let mut scene = Scene::new(width, height);
    for channel in Channel::ALL {
        for row in scene.plane_mut(channel).rows_mut() {
            for (x, value) in row.iter_mut().enumerate() {
                *value = (x % 2) as f32;
            }
        }
    }
    let halved = render::reduce(&scene, 4.0 / 3.0, PREVIEW_LONG_EDGE);
    assert_eq!((halved.width(), halved.height()), (720, 540));
    for value in halved.plane(Channel::Green).data() {
        assert!(
            (value - 0.5).abs() < 1e-5,
            "pairs average to 0.5, got {value}"
        );
    }
    let odd = render::reduce(&scene, 4.0 / 3.0, 500);
    let data = odd.plane(Channel::Red).data();
    let mean = data.iter().map(|value| f64::from(*value)).sum::<f64>() / data.len() as f64;
    assert!(
        (mean - 0.5).abs() < 1e-3,
        "area averaging keeps the mean, got {mean}"
    );
}

/// A full-render job on a small gradient through the high-pass bend with an injected
/// oscillator, at match-input resolution so the renders stay quick.
fn running_job() -> Job {
    let mut job = hpf_job(false);
    let (width, height) = (192, 144);
    let rgb: Vec<u8> = (0..width * height)
        .flat_map(|i| {
            let x = (i % width * 255 / width) as u8;
            [x, 140, 255 - x]
        })
        .collect();
    job.scene = Arc::new(Scene::from_srgb8(width, height, &rgb));
    job.preset.bend.afe = Some(AfeBend {
        inject: Some(Inject {
            wave: Wave::Sine,
            freq_hz: 700.0,
            amplitude_v: 0.05,
            phase_skew: 0.0,
        }),
        ..AfeBend::default()
    });
    job
}

fn render_ok(renderer: &mut Renderer, job: &Job) -> Output {
    renderer.render(job).outcome.expect("the job renders")
}

/// The first frame a freshly built simulator renders for `job`, as `vcb render` does.
fn power_on_frame(job: &Job) -> Vec<u8> {
    let mut fresh = Simulator::builder(((*job.camera).clone(), job.preset.clone()))
        .input_size(job.scene.width(), job.scene.height())
        .build()
        .expect("the preset builds");
    fresh.frame(&job.scene, 0).rgb().to_vec()
}

#[test]
fn the_simulator_keeps_running_and_a_power_cycle_replays_frame_zero() {
    let mut renderer = Renderer::default();
    let mut job = running_job();
    let first = render_ok(&mut renderer, &job);
    let second = render_ok(&mut renderer, &job);
    assert_eq!(
        (first.index, second.index),
        (0, 1),
        "each render is the next frame"
    );
    assert_ne!(
        first.frame.rgb(),
        second.frame.rgb(),
        "the oscillator and the noise have moved on"
    );

    job.power_cycle = 1;
    let replay = render_ok(&mut renderer, &job);
    assert_eq!(replay.index, 0, "a power cycle restarts the sequence");
    assert_eq!(
        replay.frame.rgb(),
        first.frame.rgb(),
        "and replays its first frame"
    );
    let again = render_ok(&mut renderer, &job);
    assert_eq!(
        again.index, 1,
        "the same power-cycle count does not reset again"
    );
    assert_eq!(
        power_on_frame(&job),
        first.frame.rgb(),
        "the first frame after power-on is what vcb render writes"
    );
}

#[test]
fn a_new_preset_reaches_the_running_simulator() {
    let mut renderer = Renderer::default();
    let mut job = running_job();
    let first = render_ok(&mut renderer, &job);
    assert_eq!(first.reconfigured, Reconfigured::Rebuilt, "a new simulator");
    if let Some(bus) = job.preset.bend.bus.as_mut() {
        bus.pot_kohm = 0.2;
    }
    let turned = render_ok(&mut renderer, &job);
    assert_eq!(turned.index, 1, "turning the pot keeps the camera running");
    assert!(turned.reconfigured.state_kept(), "{}", turned.reconfigured);

    job.preset.sensor = Some(SensorOverride {
        exposure_s: Some(0.02),
    });
    let exposed = render_ok(&mut renderer, &job);
    assert_eq!(exposed.index, 2, "a new exposure keeps the camera running");
    assert!(
        exposed.reconfigured.state_kept(),
        "{}",
        exposed.reconfigured
    );

    if let Some(bus) = job.preset.bend.bus.as_mut() {
        bus.target = Target::Pin(10);
    }
    let rewired = render_ok(&mut renderer, &job);
    assert_eq!(
        rewired.reconfigured,
        Reconfigured::Kept {
            bus_reset: true,
            servo_reset: false
        },
        "rewiring resets the bend alone"
    );
    assert_eq!(rewired.index, 3);

    let mut cycled = job.clone();
    cycled.power_cycle = 1;
    assert_eq!(
        render_ok(&mut renderer, &cycled).frame.rgb(),
        power_on_frame(&job),
        "after a power cycle the new settings render as a fresh camera would"
    );

    job.power_cycle = 1;
    job.preset.readout.mode = Mode::Movie;
    let movie = render_ok(&mut renderer, &job);
    assert_eq!(movie.reconfigured, Reconfigured::Rebuilt);
    assert_eq!(
        movie.index, 0,
        "a new readout geometry powers the camera on afresh"
    );

    let mut camera = (*job.camera).clone();
    camera.sensor.nominal_exposure_s *= 2.0;
    job.camera = Arc::new(camera);
    assert_eq!(
        render_ok(&mut renderer, &job).index,
        0,
        "another camera is a new simulator"
    );
}

#[test]
fn previews_and_full_renders_run_on_separate_simulators() {
    let mut renderer = Renderer::default();
    let full = running_job();
    let mut preview = running_job();
    preview.preview = true;
    preview.preset.readout.resolution = Resolution::Native;
    assert_eq!(render_ok(&mut renderer, &preview).index, 0);
    assert_eq!(render_ok(&mut renderer, &full).index, 0);
    assert_eq!(render_ok(&mut renderer, &preview).index, 1);
    assert_eq!(render_ok(&mut renderer, &full).index, 1);
}
