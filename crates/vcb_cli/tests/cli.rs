//! End-to-end runs of the `vcb` binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

use vcb_core::preset::{Mode, Resolution};
use vcb_core::{Camera, Frame, Preset, Timing};
use vcb_io::video::probe_video;

fn root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn command(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vcb"));
    command
        .args(args)
        .current_dir(root())
        .env_remove("VCB_CAMERAS");
    command
}

fn vcb(args: &[&str]) -> Output {
    command(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vcb_cli");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn path_arg(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn render_writes_the_upright_input_size() {
    let output = scratch("sample-clean.png");
    let _ = std::fs::remove_file(&output);
    let run = vcb(&[
        "render",
        "samples/sample-01.jpg",
        path_arg(&output),
        "--preset",
        "presets/a520-clean.toml",
        "--resolution",
        "match-input",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let input = vcb_io::probe_image(root().join("samples/sample-01.jpg")).unwrap();
    let written = vcb_io::probe_image(&output).unwrap();
    assert_eq!((written.width, written.height), (input.width, input.height));
    let stdout = text(&run.stdout);
    assert!(
        stdout.contains(&format!("{}x{}", input.width, input.height)) && stdout.contains("still"),
        "{stdout}"
    );
}

#[test]
fn render_writes_the_jpeg_quality_it_is_told_and_names_the_tables_otherwise() {
    let render = |name: &str, jpeg: Option<&str>| {
        let output = scratch(name);
        let _ = std::fs::remove_file(&output);
        let mut args = vec![
            "render",
            "samples/sample-01.jpg",
            path_arg(&output),
            "--preset",
            "presets/a520-clean.toml",
            "--long-edge",
            "240",
        ];
        args.extend(jpeg.iter().flat_map(|jpeg| ["--jpeg", *jpeg]));
        let run = command(&args).output().unwrap();
        assert!(run.status.success(), "stderr: {}", text(&run.stderr));
        vcb_io::read_image(&output).unwrap().to_srgb8()
    };
    let own = render("sample-jpeg-own.png", None);
    let superfine = render("sample-jpeg-superfine.png", Some("superfine"));
    let normal = render("sample-jpeg-normal.png", Some("normal"));
    assert_eq!(own, superfine, "the still's own quality is superfine");
    assert_ne!(normal, superfine);

    let refused = vcb(&[
        "render",
        "samples/sample-01.jpg",
        path_arg(&scratch("never-jpeg.png")),
        "--preset",
        "presets/a520-clean.toml",
        "--jpeg",
        "extra-fine",
    ]);
    assert!(!refused.status.success());
    let stderr = text(&refused.stderr);
    for name in ["superfine", "fine", "normal"] {
        assert!(stderr.contains(name), "{stderr}");
    }
}

#[test]
fn render_limits_the_long_edge_and_keeps_the_aspect() {
    let output = scratch("sample-long-edge.png");
    let _ = std::fs::remove_file(&output);
    let run = vcb(&[
        "render",
        "samples/sample-01.jpg",
        path_arg(&output),
        "--preset",
        "presets/a520-hpf.toml",
        "--long-edge",
        "320",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let input = vcb_io::probe_image(root().join("samples/sample-01.jpg")).unwrap();
    let written = vcb_io::probe_image(&output).unwrap();
    assert_eq!(
        written.width.max(written.height),
        320,
        "the long edge implies match-input and limits the sensor: {}x{}",
        written.width,
        written.height
    );
    let aspect = |w: u32, h: u32| f64::from(w) / f64::from(h);
    assert!(
        (aspect(written.width, written.height) / aspect(input.width, input.height) - 1.0).abs()
            < 0.01,
        "{}x{} keeps the aspect of {}x{}",
        written.width,
        written.height,
        input.width,
        input.height
    );
    assert!(
        text(&run.stdout).contains(&format!("{}x{}", written.width, written.height)),
        "{}",
        text(&run.stdout)
    );

    let refused = vcb(&[
        "render",
        "samples/sample-01.jpg",
        path_arg(&scratch("never-native.png")),
        "--preset",
        "presets/a520-hpf.toml",
        "--resolution",
        "native",
        "--long-edge",
        "320",
    ]);
    assert!(!refused.status.success());
    let stderr = text(&refused.stderr);
    assert!(stderr.contains("readout.long_edge"), "{stderr}");
    let small = vcb(&[
        "render",
        "samples/sample-01.jpg",
        path_arg(&scratch("never-small.png")),
        "--preset",
        "presets/a520-hpf.toml",
        "--long-edge",
        "8",
    ]);
    assert!(!small.status.success());
    assert!(
        text(&small.stderr).contains("--long-edge"),
        "{}",
        text(&small.stderr)
    );
}

#[test]
fn inspect_prints_the_sensor_a_long_edge_leaves() {
    let run = vcb(&[
        "inspect",
        "--preset",
        "presets/a520-clean.toml",
        "--width",
        "4000",
        "--height",
        "3000",
        "--long-edge",
        "400",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    for needle in [
        "input         4000 x 3000 px",
        "resolution    match-input, long edge at most 400 px",
        "sensor        400 x 300 photosites",
        "output        400 x 300 px",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in\n{stdout}");
    }

    let native = vcb(&[
        "inspect",
        "--preset",
        "presets/a520-clean.toml",
        "--resolution",
        "native",
    ]);
    assert!(native.status.success(), "stderr: {}", text(&native.stderr));
    assert!(
        text(&native.stdout).contains("sensor        2272 x 1704 photosites"),
        "{}",
        text(&native.stdout)
    );
}

#[test]
fn sheet_renders_every_tile_at_the_long_edge() {
    let input = gradient("sheet-input-long-edge.png", 96, 64);
    let output = scratch("sheet-long-edge.png");
    let run = vcb(&[
        "sheet",
        path_arg(&output),
        "--input",
        path_arg(&input),
        "--preset",
        "presets/a520-clean.toml",
        "presets/a520-inv.toml",
        "--long-edge",
        "48",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    let tiles: Vec<&str> = stdout
        .lines()
        .filter(|line| line.starts_with("tile"))
        .collect();
    assert!(
        tiles.len() == 2 && tiles.iter().all(|line| line.ends_with(" 48x32")),
        "both tiles render 48 x 32:\n{stdout}"
    );
    let sheet = vcb_io::probe_image(&output).unwrap();
    assert_eq!((sheet.width, sheet.height), (2 * 48 + 3 * 4, 32 + 2 * 4));
}

#[test]
fn render_honours_the_camera_directory_and_mode_override() {
    let output = scratch("sample-movie.jpg");
    let run = vcb(&[
        "render",
        "samples/sample-01.jpg",
        path_arg(&output),
        "--preset",
        "presets/a520-hpf.toml",
        "--camera-dir",
        path_arg(&root().join("cameras")),
        "--mode",
        "movie",
        "--seed",
        "9",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    assert!(text(&run.stdout).contains("movie"));
    let written = vcb_io::probe_image(&output).unwrap();
    assert!(written.width < written.height);
}

#[test]
fn render_explains_a_missing_camera() {
    let run = vcb(&[
        "render",
        "samples/sample-01.jpg",
        path_arg(&scratch("never.png")),
        "--preset",
        "presets/a520-clean.toml",
        "--camera-dir",
        "no-such-dir",
    ]);
    assert!(!run.status.success());
    assert!(text(&run.stderr).contains("a520"), "{}", text(&run.stderr));
}

#[test]
fn inspect_prints_the_derived_timing() {
    let run = vcb(&[
        "inspect",
        "--preset",
        "presets/a520-clean.toml",
        "--width",
        "640",
        "--height",
        "480",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    for needle in ["pixel clock", "line period", "frame period", "640 x 480"] {
        assert!(stdout.contains(needle), "missing {needle:?} in\n{stdout}");
    }
}

#[test]
fn presets_lists_every_preset_file() {
    let run = vcb(&["presets", "--dir", "presets"]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    let shipped = [
        ("a520-clean", "none"),
        ("a520-hpf", "bus"),
        ("a520-div", "bus"),
        ("a520-inv", "bus"),
        ("a520-full-spectrum", "optics"),
        ("a520-chlorophyll", "optics"),
        ("a520-full-spectrum-hpf", "bus,optics"),
        ("a520-brownout", "rail"),
        ("a520-sieve", "rail"),
        ("a520-dying-battery", "rail,memory"),
        ("a520-loose-sync", "clock"),
        ("a520-reclock-roll", "clock"),
        ("a520-s9000-tear", "memory"),
        ("a520-mirror-bank", "memory"),
        ("a520-heat-gun", "sensor"),
        ("a520-substrate", "sensor"),
        ("a520-reset-drag", "reset"),
        ("a520-hot-reclock", "sensor,clock"),
        ("a520-stuck-bit", "memory"),
        ("a520-hot-board", "sensor,memory"),
        ("a520-serial-noise", "serial"),
        ("a520-light-leak", "leak"),
        ("a520-open-body", "optics,leak"),
        ("a520-card-rot", "memory"),
        ("a520-strip-repeat", "memory"),
        ("a520-cloud-solarizer", "bus"),
        ("a520-dc42-solarize", "bus"),
        ("a520-ground-loop", "afe"),
        ("a520-carrier-clash", "afe"),
        ("a520-reset-ghost", "afe"),
        ("a520-a540-melt", "clocks"),
        ("a520-a530-warp", "clocks"),
        ("a520-zipper", "none"),
        ("a520-broken-panel", "sensor"),
        ("a520-tourist", "optics"),
    ];
    for (name, bends) in shipped {
        let line = stdout
            .lines()
            .find(|line| line.split_whitespace().next() == Some(name))
            .unwrap_or_else(|| panic!("missing {name} in\n{stdout}"));
        // Every shipped preset carries a one-line description, printed last and quoted.
        let (fields, description) = line
            .split_once(" description=\"")
            .unwrap_or_else(|| panic!("{name} should end with its description: {line}"));
        assert!(
            fields.ends_with(&format!("bends={bends}")),
            "{name} should list bends={bends}: {line}"
        );
        assert!(
            description.len() > 1 && description.ends_with('"'),
            "{name}'s description should be quoted and not empty: {line}"
        );
    }
    assert_eq!(stdout.lines().count(), shipped.len(), "{stdout}");
}

#[test]
fn presets_names_the_milestone_3_and_4_bends() {
    let dir = scratch("presets-milestone3");
    std::fs::create_dir_all(&dir).unwrap();
    let preset = "camera = \"a520\"\n\
                  [bend.optics]\n\
                  [bend.sensor]\n\
                  [bend.rail]\n\
                  [bend.clock]\nosc_mhz = 27.0\n\
                  [bend.memory]\n\
                  [bend.reset]\n\
                  [bend.serial]\n\
                  [bend.leak]\n";
    std::fs::write(dir.join("a520-every-new-bend.toml"), preset).unwrap();
    let run = vcb(&["presets", "--dir", path_arg(&dir)]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    assert!(
        stdout.contains("bends=optics,sensor,rail,clock,memory,reset,serial,leak"),
        "{stdout}"
    );
}

/// The ffmpeg the binary would use, if it runs.
fn ffmpeg() -> Option<PathBuf> {
    let program = std::env::var_os("VCB_FFMPEG")
        .filter(|value| !value.is_empty())
        .map_or_else(|| PathBuf::from("ffmpeg"), PathBuf::from);
    let runs = Command::new(&program)
        .arg("-version")
        .output()
        .is_ok_and(|output| output.status.success());
    runs.then_some(program)
}

/// A 2-second, 320 x 240, 10 fps test pattern; `None`, with a message, without ffmpeg.
fn clip() -> Option<&'static Path> {
    static CLIP: OnceLock<Option<PathBuf>> = OnceLock::new();
    let clip = CLIP.get_or_init(|| {
        let Some(ffmpeg) = ffmpeg() else {
            eprintln!("skipping video test: ffmpeg not found (install it or set VCB_FFMPEG)");
            return None;
        };
        let path = scratch("testsrc2.mp4");
        let status = Command::new(ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x240:rate=10")
            .args(["-t", "2", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success(), "ffmpeg could not generate the test clip");
        Some(path)
    });
    clip.as_deref()
}

fn read_text(relative: &str) -> String {
    std::fs::read_to_string(root().join(relative)).unwrap()
}

#[test]
fn render_video_keeps_the_input_frame_count_and_size() {
    let Some(clip) = clip() else { return };
    let output = scratch("clip-clean.mp4");
    let _ = std::fs::remove_file(&output);
    let run = vcb(&[
        "render-video",
        path_arg(clip),
        path_arg(&output),
        "--preset",
        "presets/a520-clean.toml",
        "--resolution",
        "match-input",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let input = probe_video(clip).unwrap();
    let written = probe_video(&output).unwrap();
    assert_eq!(
        (written.width, written.height, written.frames),
        (input.width, input.height, input.frames)
    );
    assert!((written.fps - input.fps).abs() < 1e-9, "{written}");
    let stdout = text(&run.stdout);
    assert!(
        stdout.contains("20 frames") && stdout.contains("320x240") && stdout.contains("still"),
        "{stdout}"
    );
}

#[test]
fn render_video_in_movie_mode_writes_the_movie_size() {
    let Some(clip) = clip() else { return };
    let output = scratch("clip-movie.mp4");
    let run = vcb(&[
        "render-video",
        path_arg(clip),
        path_arg(&output),
        "--preset",
        "presets/a520-clean.toml",
        "--resolution",
        "match-input",
        "--mode",
        "movie",
        "--duration",
        "1",
        "--fps",
        "15",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let camera: Camera = toml::from_str(&read_text("cameras/a520.toml")).unwrap();
    let mut preset: Preset = toml::from_str(&read_text("presets/a520-clean.toml")).unwrap();
    preset.readout.mode = Mode::Movie;
    preset.readout.resolution = Resolution::MatchInput;
    let input = probe_video(clip).unwrap();
    let timing = Timing::derive(&camera, &preset, input.width, input.height).unwrap();
    let written = probe_video(&output).unwrap();
    assert_eq!(
        (written.width, written.height),
        (timing.output_width & !1, timing.output_height & !1)
    );
    assert!(written.width < input.width, "movie readout bins and skips");
    assert_eq!(written.frames, Some(10), "one second of a 10 fps clip");
    assert!((written.fps - 15.0).abs() < 1e-9, "{written}");
}

#[test]
fn render_video_limits_the_long_edge() {
    let Some(clip) = clip() else { return };
    let output = scratch("clip-long-edge.mp4");
    let run = vcb(&[
        "render-video",
        path_arg(clip),
        path_arg(&output),
        "--preset",
        "presets/a520-clean.toml",
        "--long-edge",
        "160",
        "--duration",
        "0.5",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let written = probe_video(&output).unwrap();
    assert_eq!((written.width, written.height), (160, 120));
    assert!(
        text(&run.stdout).contains("160x120"),
        "{}",
        text(&run.stdout)
    );
}

#[test]
fn render_video_explains_a_missing_ffprobe() {
    let run = command(&[
        "render-video",
        "samples/sample-01.jpg",
        path_arg(&scratch("never.mp4")),
        "--preset",
        "presets/a520-clean.toml",
    ])
    .env("VCB_FFPROBE", root().join("no-such-ffprobe"))
    .output()
    .unwrap();
    assert!(!run.status.success());
    let stderr = text(&run.stderr);
    assert!(stderr.contains("VCB_FFPROBE"), "{stderr}");
}

#[test]
fn inspect_sizes_the_sensor_from_a_video() {
    let Some(clip) = clip() else { return };
    let run = vcb(&[
        "inspect",
        "--preset",
        "presets/a520-clean.toml",
        "--video",
        path_arg(clip),
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    assert!(stdout.contains("input         320 x 240 px"), "{stdout}");
    assert!(stdout.contains("20 frames"), "{stdout}");
}

/// Writes a `width` by `height` colour gradient as PNG and returns its path.
fn gradient(name: &str, width: u32, height: u32) -> PathBuf {
    let rgb = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| [(x * 255 / width) as u8, (y * 255 / height) as u8, 128])
        })
        .collect();
    let path = scratch(name);
    let frame = Frame::from_rgb(width, height, rgb);
    vcb_io::write_frame(&path, &frame, vcb_io::Format::Png).unwrap();
    path
}

#[test]
fn sheet_tiles_renders_then_images_row_major() {
    let input = gradient("sheet-input.png", 96, 64);
    let extra = gradient("sheet-extra.png", 30, 60);
    let output = scratch("sheet.png");
    let run = vcb(&[
        "sheet",
        path_arg(&output),
        "--input",
        path_arg(&input),
        "--preset",
        "presets/a520-clean.toml",
        "presets/a520-hpf.toml",
        "--resolution",
        "match-input",
        "--image",
        path_arg(&extra),
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    // Three tiles: two columns and two rows of cells the size of the first render,
    // separated and framed by 4-pixel gaps.
    let sheet = vcb_io::read_image(&output).unwrap();
    assert_eq!(
        (sheet.width(), sheet.height()),
        (2 * 96 + 3 * 4, 2 * 64 + 3 * 4)
    );
    let stdout = text(&run.stdout);
    for needle in [
        "tile 0",
        "a520-clean",
        "tile 1",
        "a520-hpf",
        "tile 2",
        "sheet-extra",
    ] {
        assert!(stdout.contains(needle), "missing {needle:?} in\n{stdout}");
    }
    let pixels = Frame::from_rgb(sheet.width(), sheet.height(), sheet.to_srgb8());
    let background = pixels.pixel(0, 0);
    let (right, bottom) = (sheet.width() - 1, sheet.height() - 1);
    assert_eq!(
        pixels.pixel(right, bottom),
        background,
        "the fourth cell is empty"
    );
    assert_ne!(pixels.pixel(4 + 48, 4 + 32), background, "tile 0 is drawn");
}

#[test]
fn sheet_honours_columns_and_cell_size() {
    let input = gradient("sheet-input-small.png", 96, 64);
    let output = scratch("sheet-cells.png");
    let run = vcb(&[
        "sheet",
        path_arg(&output),
        "--input",
        path_arg(&input),
        "--preset",
        "presets/a520-clean.toml",
        "--preset",
        "presets/a520-inv.toml",
        "--cols",
        "1",
        "--cell",
        "50x40",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let sheet = vcb_io::probe_image(&output).unwrap();
    assert_eq!((sheet.width, sheet.height), (50 + 2 * 4, 2 * 40 + 3 * 4));
}

#[test]
fn presets_prints_the_description_after_the_bends() {
    let dir = scratch("presets-described");
    std::fs::create_dir_all(&dir).unwrap();
    let described = "camera = \"a520\"\n\
                     description = \"Contours from the \\\"bus\\\" bend's capacitor.\"\n\
                     [bend.bus]\nsource_pins = [10, 9]\ntarget = \"pin:11\"\n\
                     function = \"bypass\"\ncap_uf = 1.0\npot_kohm = 0.05\n";
    std::fs::write(dir.join("a520-described.toml"), described).unwrap();
    std::fs::write(dir.join("a520-plain.toml"), "camera = \"a520\"\n").unwrap();
    let run = vcb(&["presets", "--dir", path_arg(&dir)]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    let line = |name: &str| {
        stdout
            .lines()
            .find(|line| line.split_whitespace().next() == Some(name))
            .unwrap_or_else(|| panic!("missing {name} in\n{stdout}"))
            .to_owned()
    };
    assert!(
        line("a520-described")
            .ends_with("bends=bus description=\"Contours from the \\\"bus\\\" bend's capacitor.\""),
        "the description follows the bends, quoted: {stdout}"
    );
    assert!(
        line("a520-plain").ends_with("bends=none"),
        "a preset without a description ends at its bends: {stdout}"
    );
}

/// Returns `from + (to - from) * i / n` rounded down, in integer arithmetic.
fn ramp(from: i64, to: i64, i: u32, n: u32) -> u8 {
    (from + (to - from) * i64::from(i) / i64::from(n)) as u8
}

/// The golden tests' synthetic scene (`crates/vcb_core/tests/golden.rs`), written as PNG.
///
/// A 160 by 120 gradient with a near-white disc at (112, 40), radius 24, and a
/// near-black rectangle over columns 16 to 71 and rows 72 to 107.
fn golden_scene(name: &str) -> PathBuf {
    let (width, height) = (160, 120);
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (i64::from(x) - 112, i64::from(y) - 40);
            let pixel = if dx * dx + dy * dy <= 24 * 24 {
                [255, 252, 244]
            } else if (16..72).contains(&x) && (72..108).contains(&y) {
                [10, 9, 12]
            } else {
                [
                    ramp(220, 40, x, width - 1),
                    ramp(50, 200, y, height - 1),
                    ramp(60, 210, x, width - 1),
                ]
            };
            rgb.extend(pixel);
        }
    }
    let path = scratch(name);
    vcb_io::write_frame(
        &path,
        &Frame::from_rgb(width, height, rgb),
        vcb_io::Format::Png,
    )
    .unwrap();
    path
}

/// The binary renders the golden frames, in the profile the tests were built in.
///
/// `vcb_core`'s golden tests hold the frames' hashes; `cargo test --release` runs this
/// against the release build, so a debug and a release `vcb` give the golden bytes.
/// The presets lean on the transcendental maths: the hot board's heat and decaying
/// cells, the ground loop's hum.
#[test]
fn render_reproduces_the_golden_frames() {
    let input = golden_scene("golden-scene.png");
    for name in ["a520-hot-board", "a520-ground-loop"] {
        let output = scratch(&format!("golden-{name}.png"));
        let run = vcb(&[
            "render",
            path_arg(&input),
            path_arg(&output),
            "--preset",
            &format!("presets/{name}.toml"),
            "--mode",
            "still",
            "--resolution",
            "match-input",
        ]);
        assert!(run.status.success(), "stderr: {}", text(&run.stderr));
        let rgb = vcb_io::read_image(&output).unwrap().to_srgb8();
        let hash = rgb.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        let golden = read_text(&format!("crates/vcb_core/tests/golden/{name}.hash"));
        assert_eq!(format!("{hash:016x}"), golden.trim(), "{name}");
    }
}

/// An empty scratch directory named `name`.
fn fresh_dir(name: &str) -> PathBuf {
    let dir = scratch(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The paths `vcb roll` printed, one per written file, in order.
fn rolled_paths(stdout: &str) -> Vec<PathBuf> {
    stdout
        .lines()
        .filter(|line| !line.starts_with("seed "))
        .map(|line| PathBuf::from(line.split(" seed=").next().unwrap()))
        .collect()
}

/// The one path of `paths`.
fn only(paths: Vec<PathBuf>) -> PathBuf {
    let [path] = <[PathBuf; 1]>::try_from(paths)
        .unwrap_or_else(|paths| panic!("one file expected, got {paths:?}"));
    path
}

/// Loads a preset file as every command does.
fn load(path: &Path) -> Preset {
    toml::from_str(&std::fs::read_to_string(path).unwrap())
        .unwrap_or_else(|error| panic!("{} does not load: {error}", path.display()))
}

#[test]
fn roll_writes_the_same_named_presets_for_the_same_seed() {
    let camera: Camera = toml::from_str(&read_text("cameras/a520.toml")).unwrap();
    let roll = |name: &str| {
        let dir = fresh_dir(name);
        let run = vcb(&[
            "roll",
            "--out",
            path_arg(&dir),
            "--seed",
            "11",
            "--count",
            "6",
            "--severity",
            "broken",
        ]);
        assert!(run.status.success(), "stderr: {}", text(&run.stderr));
        let stdout = text(&run.stdout);
        assert!(stdout.starts_with("seed 11\n"), "{stdout}");
        (dir, rolled_paths(&stdout))
    };
    let (first_dir, first) = roll("roll-first");
    let (second_dir, second) = roll("roll-second");
    assert_eq!(first.len(), 6, "{first:?}");
    let names: Vec<_> = first.iter().map(|path| path.file_name().unwrap()).collect();
    let unique: std::collections::BTreeSet<_> = names.iter().collect();
    assert_eq!(
        unique.len(),
        6,
        "names are unique within the run: {names:?}"
    );
    assert_eq!(
        names,
        second
            .iter()
            .map(|path| path.file_name().unwrap())
            .collect::<Vec<_>>()
    );
    for (index, (a, b)) in first.iter().zip(&second).enumerate() {
        assert!(a.starts_with(&first_dir) && b.starts_with(&second_dir));
        assert_eq!(
            std::fs::read(a).unwrap(),
            std::fs::read(b).unwrap(),
            "{} differs between two runs of the same seed",
            a.display()
        );
        let preset = load(a);
        preset.validate().unwrap();
        assert_eq!(
            preset.seed,
            11 + index as u64,
            "each roll takes the next seed"
        );
        let name = vcb_core::random::name(&preset).expect("a rolled name");
        let stem = vcb_core::random::file_stem(&preset).unwrap();
        assert_eq!(
            a.file_stem().unwrap().to_str(),
            Some(stem.as_str()),
            "{name}"
        );
        // The preset resolves against the camera, as every command needs.
        Timing::derive(&camera, &preset, 640, 480).unwrap();
    }

    // `vcb presets` and `vcb sheet` take the output as it is.
    let listed = vcb(&["presets", "--dir", path_arg(&first_dir)]);
    assert!(listed.status.success(), "stderr: {}", text(&listed.stderr));
    let listing = text(&listed.stdout);
    assert_eq!(listing.lines().count(), 6, "{listing}");
    assert!(!listing.contains("invalid"), "{listing}");
    assert!(
        listing.lines().all(|line| line.contains(" description=\"")),
        "{listing}"
    );
    let input = gradient("roll-sheet-input.png", 96, 64);
    let sheet = scratch("roll-sheet.png");
    let mut args = vec![
        "sheet".to_owned(),
        path_arg(&sheet).to_owned(),
        "--input".to_owned(),
        path_arg(&input).to_owned(),
        "--long-edge".to_owned(),
        "48".to_owned(),
        "--preset".to_owned(),
    ];
    args.extend(first.iter().map(|path| path_arg(path).to_owned()));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let run = vcb(&args);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let tiles = text(&run.stdout)
        .lines()
        .filter(|line| line.starts_with("tile"))
        .count();
    assert_eq!(tiles, 6);
}

#[test]
fn roll_never_overwrites_a_different_preset_of_the_same_name() {
    let dir = fresh_dir("roll-kept");
    let args = [
        "roll",
        "--out",
        path_arg(&dir),
        "--seed",
        "5",
        "--severity",
        "gentle",
    ];
    let first = vcb(&args);
    assert!(first.status.success(), "stderr: {}", text(&first.stderr));
    let path = only(rolled_paths(&text(&first.stdout)));
    // The same roll again writes the same file in place.
    let again = vcb(&args);
    assert_eq!(
        rolled_paths(&text(&again.stdout)),
        std::slice::from_ref(&path)
    );
    // An edited preset of that name is kept, and the roll takes a suffix.
    let edited = format!(
        "{}\n# kept by hand\n",
        std::fs::read_to_string(&path).unwrap()
    );
    std::fs::write(&path, &edited).unwrap();
    let third = vcb(&args);
    assert!(third.status.success(), "stderr: {}", text(&third.stderr));
    let suffixed = only(rolled_paths(&text(&third.stdout)));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    let stem = path.file_stem().unwrap().to_str().unwrap();
    assert_eq!(
        suffixed.file_name().unwrap().to_str().unwrap(),
        format!("{stem}-2.toml")
    );
}

#[test]
fn roll_draws_a_seed_from_the_clock_and_prints_it() {
    let dir = fresh_dir("roll-clock");
    let run = vcb(&["roll", "--out", path_arg(&dir), "--family", "power"]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    let seed = stdout
        .strip_prefix("seed ")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("the seed comes first: {stdout}"));
    assert!(
        stdout.contains(&format!("repeat this run with --seed {seed}")),
        "{stdout}"
    );
    let path = only(rolled_paths(&stdout));
    let preset = load(&path);
    assert_eq!(
        preset.bend.sections(),
        ["rail"],
        "a power roll holds the rail"
    );
    let repeat = fresh_dir("roll-clock-repeat");
    let run = vcb(&[
        "roll",
        "--out",
        path_arg(&repeat),
        "--family",
        "power",
        "--seed",
        seed,
    ]);
    let again = only(rolled_paths(&text(&run.stdout)));
    assert_eq!(
        std::fs::read(&path).unwrap(),
        std::fs::read(&again).unwrap()
    );
}

#[test]
fn roll_from_a_preset_rebuilds_one_section_and_keeps_the_rest() {
    let source = load(&root().join("presets/a520-dying-battery.toml"));
    let dir = fresh_dir("roll-section");
    let run = vcb(&[
        "roll",
        "--out",
        path_arg(&dir),
        "--from",
        "presets/a520-dying-battery.toml",
        "--section",
        "rail",
        "--severity",
        "wrecked",
        "--seed",
        "3",
        "--count",
        "3",
    ]);
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let paths = rolled_paths(&text(&run.stdout));
    assert_eq!(paths.len(), 3);
    for (path, seed) in paths.iter().zip(3..) {
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            format!("a520-dying-battery-rail-{seed}.toml")
        );
        let rolled = load(path);
        rolled.validate().unwrap();
        assert_ne!(
            rolled.bend.rail, source.bend.rail,
            "the rail is rolled anew"
        );
        // Everything but the rail and the description stays the source's, its noise seed included.
        let mut rest = rolled.clone();
        rest.bend.rail = source.bend.rail;
        rest.description.clone_from(&source.description);
        assert_eq!(rest, source, "{}", path.display());
        let description = rolled.description.as_deref().unwrap();
        assert!(
            description.starts_with("a520-dying-battery: ") && description.contains("rail"),
            "{description}"
        );
    }

    let family = vcb(&[
        "roll",
        "--out",
        path_arg(&dir),
        "--from",
        "presets/a520-hpf.toml",
        "--family",
        "memory",
        "--seed",
        "8",
    ]);
    assert!(family.status.success(), "stderr: {}", text(&family.stderr));
    let path = only(rolled_paths(&text(&family.stdout)));
    let hpf = load(&root().join("presets/a520-hpf.toml"));
    let rolled = load(&path);
    assert!(rolled.bend.memory.is_some());
    assert_eq!(rolled.bend.bus, hpf.bend.bus);
    assert_eq!(rolled.seed, hpf.seed);
}

#[test]
fn roll_with_hands_adds_the_drift_of_the_same_seed_and_band() {
    let dir = fresh_dir("roll-hands");
    let args = |hands: bool| {
        let mut args = vec![
            "roll",
            "--out",
            path_arg(&dir),
            "--seed",
            "21",
            "--severity",
            "wrecked",
        ];
        if hands {
            args.push("--hands");
        }
        args
    };
    let plain = vcb(&args(false));
    assert!(plain.status.success(), "stderr: {}", text(&plain.stderr));
    let still = load(&only(rolled_paths(&text(&plain.stdout))));
    assert!(still.drift.is_none(), "a roll for a still has no hands");
    std::fs::remove_dir_all(&dir).unwrap();
    let run = vcb(&args(true));
    assert!(run.status.success(), "stderr: {}", text(&run.stderr));
    let stdout = text(&run.stdout);
    assert!(stdout.contains(" hands=\""), "{stdout}");
    let path = only(rolled_paths(&stdout));
    let video = load(&path);
    assert_eq!(
        video.drift,
        Some(vcb_core::random::roll_drift(
            21,
            vcb_core::random::Band::Wrecked
        ))
    );
    // The hands change nothing of the camera itself.
    let mut camera_only = video.clone();
    camera_only.drift = None;
    assert_eq!(camera_only, still);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .starts_with("# Rolled by the virtual camera bender: vcb roll --camera a520")
            && std::fs::read_to_string(&path)
                .unwrap()
                .lines()
                .next()
                .unwrap()
                .ends_with(" --hands")
    );

    // From a preset, --hands alone rolls the hands and keeps everything else.
    let from = vcb(&[
        "roll",
        "--out",
        path_arg(&dir),
        "--from",
        "presets/a520-hpf.toml",
        "--hands",
        "--seed",
        "2",
    ]);
    assert!(from.status.success(), "stderr: {}", text(&from.stderr));
    let path = only(rolled_paths(&text(&from.stdout)));
    assert_eq!(
        path.file_name().unwrap().to_str().unwrap(),
        "a520-hpf-hands-2.toml"
    );
    let rolled = load(&path);
    let hpf = load(&root().join("presets/a520-hpf.toml"));
    assert!(rolled.drift.is_some());
    let mut rest = rolled;
    rest.drift = hpf.drift;
    assert_eq!(rest, hpf);
}

#[test]
fn roll_explains_unknown_families_bands_and_missing_parts() {
    let dir = fresh_dir("roll-refused");
    let refused = |args: &[&str], needles: &[&str]| {
        let mut all = vec!["roll", "--out", path_arg(&dir)];
        all.extend(args);
        let run = vcb(&all);
        assert!(!run.status.success(), "{args:?} should fail");
        let stderr = text(&run.stderr);
        for needle in needles {
            assert!(
                stderr.contains(needle),
                "{args:?}: missing {needle:?} in {stderr}"
            );
        }
    };
    refused(&["--family", "lens"], &["lens", "optics", "processor"]);
    refused(&["--severity", "hard"], &["hard", "gentle", "explore"]);
    refused(&["--section", "rail"], &["--from"]);
    refused(
        &["--from", "presets/a520-hpf.toml"],
        &["--family", "--section", "--hands"],
    );
    refused(
        &["--from", "presets/a520-hpf.toml", "--section", "lens"],
        &["lens", "processor"],
    );
    refused(&["--count", "0"], &["--count"]);
    assert!(
        std::fs::read_dir(&dir).map_or(true, |mut entries| entries.next().is_none()),
        "a refused roll writes nothing"
    );
}

/// Every frame of a video, decoded.
fn decoded(path: &Path) -> Vec<vcb_core::Scene> {
    let mut reader =
        vcb_io::video::VideoReader::open(path, vcb_io::video::ReadOptions::default()).unwrap();
    let mut frames = Vec::new();
    while let Some(frame) = reader.next_frame().unwrap() {
        frames.push(frame);
    }
    frames
}

/// A copy of a shipped preset with `drift` appended, written to the scratch directory.
fn drifting(preset: &str, name: &str, drift: &str) -> PathBuf {
    let path = scratch(name);
    let text = format!(
        "{}\n[drift]\n{drift}\n",
        read_text(&format!("presets/{preset}.toml"))
    );
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn render_video_moves_the_knobs_of_a_drifting_preset() {
    let Some(clip) = clip() else { return };
    let render = |preset: &Path, name: &str| {
        let output = scratch(name);
        let _ = std::fs::remove_file(&output);
        let run = vcb(&[
            "render-video",
            path_arg(clip),
            path_arg(&output),
            "--preset",
            path_arg(preset),
            "--long-edge",
            "160",
            "--duration",
            "1",
        ]);
        assert!(run.status.success(), "stderr: {}", text(&run.stderr));
        (decoded(&output), text(&run.stderr))
    };
    let plain = render(
        &root().join("presets/a520-brownout.toml"),
        "clip-brownout.mp4",
    );
    let inert = drifting(
        "a520-brownout",
        "brownout-inert.toml",
        "wander_frac = 0.0\njog_hz = 0.0",
    );
    let still = render(&inert, "clip-brownout-inert.mp4");
    assert_eq!(still.0, plain.0, "hands that move nothing change no frame");
    assert!(!still.1.contains("note: the knobs"), "{}", still.1);
    let moving = drifting(
        "a520-brownout",
        "brownout-drift.toml",
        "wander_frac = 0.6\nspeed_hz = 4.0",
    );
    let drifted = render(&moving, "clip-brownout-drift.mp4");
    assert!(
        drifted
            .1
            .contains("note: the knobs wander 60 % of their span"),
        "{}",
        drifted.1
    );
    assert_eq!(drifted.0.len(), plain.0.len());
    assert_ne!(drifted.0.last(), plain.0.last(), "the hands move the rail");

    let inspect = vcb(&["inspect", "--preset", path_arg(&moving)]);
    assert!(
        text(&inspect.stdout).contains(
            "drift         the knobs wander 60 % of their span, a new heading every 0.25 s; no jogs"
        ),
        "{}",
        text(&inspect.stdout)
    );
}
