//! Screenshots of the app's window drawn offscreen, with no display, window or surface.
//!
//! [`capture`] runs the real [`App`] as eframe would, its logic and ui passes in one
//! egui pass after the other, and draws the last pass with `egui-wgpu` into a texture
//! of the GPU, which it reads back as a frame. Nothing reaches the screen, so it works
//! with the display asleep, the session locked or no one logged in at the console,
//! where the window of [`crate::app::SCREENSHOT_ENV`] never paints. A [`Shot`] says what
//! a person would set up first: the image in front of the lens, a preset, the window's
//! size, a roll, the panel or block the inspector is scrolled to, an open gallery, where
//! the pointer rests (to show a tooltip); the capture waits until the render worker has
//! finished the full render and the gallery its thumbnails, so the picture shows the
//! rendered image and not a spinner.
//!
//! `cargo run --release -p vcb_app --example screenshot -- --help` is the command line
//! over it. The GPU is the system's default adapter (Metal on macOS, Vulkan, DirectX 12
//! or OpenGL elsewhere); without one, [`capture`] fails with the reason.

use std::path::Path;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};
use eframe::App as _;
use eframe::egui::{self, Event, FullOutput, Pos2, RawInput, Rect};
use eframe::egui_wgpu::{self, wgpu};
use vcb_core::Frame;

use crate::app::{App, Command, Setup};

/// Time between two passes, in seconds of the window's clock: a 30 Hz display.
///
/// The passes run as fast as the CPU allows; the clock only drives egui's animations,
/// the scrolling and the tooltip's delay.
const PASS_S: f64 = 1.0 / 30.0;

/// Passes run after everything has settled, so animations end and a tooltip shows.
///
/// Two seconds of the window's clock: a switch's slide, a scroll to a block and the
/// tooltip's delay all finish well within it.
const SETTLE_PASSES: usize = 60;

/// How long the GPU may take to finish drawing and copying one frame.
const GPU_TIMEOUT: Duration = Duration::from_secs(10);

/// Pause between two passes while the app waits for its workers.
const POLL: Duration = Duration::from_millis(5);

/// What to set up before the screenshot is taken.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    /// The image or video in front of the lens and the camera and preset folders.
    pub setup: Setup,
    /// The window's inner size in points.
    pub size: [f32; 2],
    /// Pixels per point: 1 for a standard display, 2 for a Retina display.
    pub pixels_per_point: f32,
    /// What to ask of the app once its image is loaded, in order; reveals come last.
    pub commands: Vec<Command>,
    /// Where the pointer rests, in points from the window's top left, if anywhere.
    pub pointer: Option<[f32; 2]>,
    /// How long to wait for the renders, the thumbnails and the file to open.
    pub timeout: Duration,
}

impl Shot {
    /// A shot of the app's default window, 1400 by 900 points at one pixel per point, with `path` open.
    #[must_use]
    pub fn new(setup: Setup) -> Self {
        Self {
            setup,
            size: [1400.0, 900.0],
            pixels_per_point: 1.0,
            commands: Vec::new(),
            pointer: None,
            timeout: Duration::from_mins(3),
        }
    }
}

/// Runs the app as `shot` sets it up and returns its window as the last pass drew it.
///
/// # Errors
///
/// Fails if no GPU adapter or device can be had, if the app does not settle within
/// the shot's timeout (the message names what it still waited for), or if the GPU
/// fails to draw or copy the frame.
pub fn capture(shot: &Shot) -> Result<Frame> {
    let mut gpu = Gpu::new()?;
    let ctx = egui::Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let mut window = Window {
        app: App::with_setup(&cc, shot.setup.clone()),
        frame: eframe::Frame::_new_kittest(),
        ctx,
        clock: 0.0,
        shot,
        pointed: false,
    };
    let deadline = Instant::now() + shot.timeout;
    let mut output = window.pass(&mut gpu);
    if shot.setup.path.is_some() {
        while !window.app.has_source() {
            wait(deadline, "the image to open")?;
            output = window.pass(&mut gpu);
        }
    }
    let (reveals, rest): (Vec<&Command>, Vec<&Command>) = shot
        .commands
        .iter()
        .partition(|command| matches!(command, Command::Reveal(_)));
    for command in rest {
        window.app.command(&window.ctx, command.clone());
        output = window.pass(&mut gpu);
    }
    output = window.settle(&mut gpu, deadline, output)?;
    for command in reveals {
        window.app.command(&window.ctx, command.clone());
        output = window.pass(&mut gpu);
    }
    output = window.settle(&mut gpu, deadline, output)?;
    let frame = gpu.render(&window.ctx, &output)?;
    // Hand the textures to one more pass, as a renderer would, before the context goes.
    let mut last = window.ctx.run_ui(RawInput::default(), |_| {});
    gpu.textures(&mut last);
    Ok(frame)
}

/// Writes the window `shot` sets up to `path` as PNG.
///
/// # Errors
///
/// Fails as [`capture`] does, or if the file cannot be written.
pub fn save(shot: &Shot, path: &Path) -> Result<()> {
    let frame = capture(shot)?;
    vcb_io::write_frame(path, &frame, vcb_io::Format::Png)
        .with_context(|| format!("cannot write {}", path.display()))
}

/// The app with the context it draws into, as a window would hold them.
struct Window<'a> {
    ctx: egui::Context,
    app: App,
    frame: eframe::Frame,
    clock: f64,
    shot: &'a Shot,
    /// Whether the pointer has moved to where the shot rests it.
    pointed: bool,
}

impl Window<'_> {
    /// Runs one logic and ui pass, as eframe's native pass does, and uploads its textures.
    fn pass(&mut self, gpu: &mut Gpu) -> FullOutput {
        self.clock += PASS_S;
        let [width, height] = self.shot.size;
        let mut events = Vec::new();
        // The pointer moves there once and rests, so the tooltip's delay can run out.
        if let Some([x, y]) = self.shot.pointer.filter(|_| !self.pointed) {
            events.push(Event::PointerMoved(Pos2::new(x, y)));
            self.pointed = true;
        }
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, height))),
            time: Some(self.clock),
            predicted_dt: PASS_S as f32,
            events,
            focused: true,
            ..RawInput::default()
        };
        if let Some(viewport) = input.viewports.get_mut(&input.viewport_id) {
            viewport.native_pixels_per_point = Some(self.shot.pixels_per_point);
            viewport.inner_rect = input.screen_rect;
            viewport.focused = Some(true);
        }
        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(input, |ui| {
            app.logic(ui.ctx(), frame);
            app.ui(ui, frame);
        });
        gpu.textures(&mut output);
        output
    }

    /// Runs passes until the app is idle, then [`SETTLE_PASSES`] more; returns the last.
    fn settle(
        &mut self,
        gpu: &mut Gpu,
        deadline: Instant,
        mut output: FullOutput,
    ) -> Result<FullOutput> {
        while let Some(awaited) = self.app.awaiting() {
            wait(deadline, awaited)?;
            output = self.pass(gpu);
        }
        for _ in 0..SETTLE_PASSES {
            output = self.pass(gpu);
        }
        Ok(output)
    }
}

/// Fails once `deadline` has passed, naming what was awaited; otherwise pauses briefly.
fn wait(deadline: Instant, awaited: &str) -> Result<()> {
    if Instant::now() > deadline {
        bail!("timed out waiting for {awaited}");
    }
    std::thread::sleep(POLL);
    Ok(())
}

/// The GPU device, its queue and egui's renderer.
struct Gpu {
    state: egui_wgpu::RenderState,
}

impl Gpu {
    /// Opens the default adapter with no surface.
    fn new() -> Result<Self> {
        let setup = egui_wgpu::WgpuSetup::without_display_handle();
        let instance = block_on(setup.new_instance());
        let configuration = egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup,
            ..egui_wgpu::WgpuConfiguration::default()
        };
        let state = block_on(egui_wgpu::RenderState::create(
            &configuration,
            &instance,
            None,
            egui_wgpu::RendererOptions::default(),
        ))
        .map_err(|error| anyhow!("cannot open a GPU device for offscreen drawing: {error}"))?;
        tracing::info!(
            name: "app.offscreen.adapter",
            adapter = state.adapter.get_info().name,
            backend = ?state.adapter.get_info().backend,
            "opened"
        );
        Ok(Self { state })
    }

    /// Uploads the textures a pass set and frees those it let go.
    fn textures(&mut self, output: &mut FullOutput) {
        let mut delta = std::mem::take(&mut output.textures_delta);
        let mut renderer = self.state.renderer.write();
        for (id, images) in &delta.set {
            for image in images {
                renderer.update_texture(&self.state.device, &self.state.queue, *id, image);
            }
        }
        for id in &delta.free {
            renderer.free_texture(id);
        }
        // Applied: the delta may go.
        delta.clear();
    }

    /// Draws `output` into a texture the window's size and reads it back as a frame.
    fn render(&mut self, ctx: &egui::Context, output: &FullOutput) -> Result<Frame> {
        let device = &self.state.device;
        let queue = &self.state.queue;
        let pixels_per_point = output.pixels_per_point;
        let size = ctx.content_rect().size() * pixels_per_point;
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [size.x.round() as u32, size.y.round() as u32],
            pixels_per_point,
        };
        let [width, height] = screen.size_in_pixels;
        if width == 0 || height == 0 {
            bail!("the window has no area: {width} × {height} px");
        }
        let primitives = ctx.tessellate(output.shapes.clone(), pixels_per_point);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("vcb-offscreen"),
            size: extent(width, height),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.state.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("vcb-offscreen"),
        });
        let mut renderer = self.state.renderer.write();
        let callbacks = renderer.update_buffers(device, queue, &mut encoder, &primitives, &screen);
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("vcb-offscreen"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..wgpu::RenderPassDescriptor::default()
            })
            .forget_lifetime();
        renderer.render(&mut pass, &primitives, &screen);
        drop(pass);
        drop(renderer);
        self.read_back(&texture, encoder, callbacks)
    }

    /// Copies `texture` out after the commands of `encoder` and `callbacks` and returns it as a frame.
    fn read_back(
        &self,
        texture: &wgpu::Texture,
        mut encoder: wgpu::CommandEncoder,
        callbacks: Vec<wgpu::CommandBuffer>,
    ) -> Result<Frame> {
        let device = &self.state.device;
        let (width, height) = (texture.width(), texture.height());
        let bytes_per_row = padded_row(width);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vcb-offscreen-readback"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: None,
                },
            },
            extent(width, height),
        );
        let submission = self
            .state
            .queue
            .submit(callbacks.into_iter().chain([encoder.finish()]));
        let slice = buffer.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            // The receiver waits below; a send fails only if it has gone.
            drop(sender.send(result));
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(GPU_TIMEOUT),
            })
            .map_err(|error| anyhow!("the GPU did not finish the frame: {error}"))?;
        receiver
            .recv()
            .context("the GPU dropped the frame's copy")?
            .map_err(|error| anyhow!("cannot read the frame back from the GPU: {error}"))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|error| anyhow!("cannot read the frame back from the GPU: {error}"))?;
        let order = channel_order(self.state.target_format)?;
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for row in mapped.chunks_exact(bytes_per_row as usize) {
            let (pixels, _) = row[..width as usize * 4].as_chunks::<4>();
            for pixel in pixels {
                rgb.extend(order.map(|channel| pixel[channel]));
            }
        }
        Ok(Frame::from_rgb(width, height, rgb))
    }
}

/// The extent of a texture `width` by `height` pixels.
fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

/// Bytes of one row of an RGBA texture of `width` pixels, padded as a texture copy requires.
fn padded_row(width: u32) -> u32 {
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    (width * 4).div_ceil(align) * align
}

/// Where red, green and blue sit in a pixel of `format`.
fn channel_order(format: wgpu::TextureFormat) -> Result<[usize; 3]> {
    match format {
        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => Ok([0, 1, 2]),
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => Ok([2, 1, 0]),
        other => Err(anyhow!("cannot read back a frame in the format {other:?}")),
    }
}

/// Runs `future` to completion on this thread.
///
/// The GPU's futures on native platforms are ready at once or after a short wait for
/// the driver; nothing else is polled, so a no-op waker and a short sleep suffice.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Parses `"1400x900"` into a window size in points.
///
/// # Errors
///
/// Fails unless the text is two positive numbers joined by `x`.
pub fn parse_size(text: &str) -> Result<[f32; 2]> {
    let (width, height) = text
        .split_once(['x', '×'])
        .ok_or_else(|| anyhow!("a size is WIDTHxHEIGHT, got \"{text}\""))?;
    let parse = |part: &str| -> Result<f32> {
        let value: f32 = part
            .trim()
            .parse()
            .with_context(|| format!("\"{part}\" is not a number of points"))?;
        if value >= 1.0 && value.is_finite() {
            Ok(value)
        } else {
            Err(anyhow!(
                "a window side must be at least one point, got {value}"
            ))
        }
    };
    Ok([parse(width)?, parse(height)?])
}
