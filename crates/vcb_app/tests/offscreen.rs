//! The window drawn offscreen: the real app's passes rendered on the GPU without a display.
//!
//! Skipped, with a note, where no GPU adapter can be opened (a headless machine without
//! a software rasteriser).

use std::path::{Path, PathBuf};

use vcb_app::app::{Command, Setup};
use vcb_app::offscreen::{self, Shot};
use vcb_app::panels::{Block, Target};
use vcb_core::Frame;

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// A small photo of two halves, red and blue, on disk.
fn photo() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vcb_app_offscreen");
    std::fs::create_dir_all(&dir).expect("scratch folder");
    let path = dir.join("halves.png");
    let (width, height) = (64, 48);
    let rgb = (0..width * height)
        .flat_map(|i| {
            if i % width < width / 2 {
                [200, 40, 40]
            } else {
                [40, 40, 200]
            }
        })
        .collect();
    vcb_io::write_frame(
        &path,
        &Frame::from_rgb(width, height, rgb),
        vcb_io::Format::Png,
    )
    .expect("the photo is written");
    path
}

#[test]
fn the_window_is_drawn_offscreen_at_its_size_with_the_render_in_it() {
    let mut shot = Shot::new(Setup {
        path: Some(photo()),
        camera_dir: root().join("cameras"),
        presets_dir: root().join("presets"),
        screenshot: None,
    });
    shot.size = [1100.0, 700.0];
    shot.pixels_per_point = 1.5;
    shot.commands = vec![
        Command::Preset(root().join("presets/a520-clean.toml")),
        Command::Reveal(Target::Block(Block::Lens)),
    ];
    let frame = match offscreen::capture(&shot) {
        Ok(frame) => frame,
        Err(error) if format!("{error:#}").contains("GPU device") => {
            eprintln!("skipping the offscreen test: {error:#}");
            return;
        }
        Err(error) => panic!("the offscreen capture failed: {error:#}"),
    };
    assert_eq!(
        (frame.width(), frame.height()),
        (1650, 1050),
        "the window's size in points times the pixels per point"
    );
    let pixel = |x: u32, y: u32| {
        let at = ((y * frame.width() + x) * 3) as usize;
        [frame.rgb()[at], frame.rgb()[at + 1], frame.rgb()[at + 2]]
    };
    // The panels' grey fills the inspector's corner; the render, red over blue, the viewport.
    assert_eq!(pixel(frame.width() - 4, frame.height() / 2), [0x1F; 3]);
    let row = frame.height() / 2;
    let (mut reds, mut blues) = (0, 0);
    for x in 0..frame.width() * 2 / 3 {
        let [r, _, b] = pixel(x, row);
        reds += usize::from(r > 120 && b < 90);
        blues += usize::from(b > 120 && r < 90);
    }
    assert!(
        reds > 50 && blues > 50,
        "the rendered photo shows in the viewport: {reds} red and {blues} blue pixels"
    );
}
