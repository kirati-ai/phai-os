//! Phai's water-drop glass drawn by the graphics card (docs/theme-plan.md 4; phai-os's request 2,
//! phai-os blueprint 2.6: "the full glass on a machine with a card, the plain one still on a VM").
//! The grove of a theme's `grove(colour, depths, speed)` with a lens and a rim of light at every
//! frosted control, drawn off screen into RGBA pixels: a Windows form puts them behind its
//! controls, a Phai OS form under its own. The scene is phai-os's glass.js, in WGSL (`glass.wgsl`).
//!
//! [`Glass::new`] is None where there is no card to draw with (a VM without one, a driver that
//! will not): the CPU's grove (phai-theme's `Grove::paint`) is drawn then, as before.

pub mod card;
pub mod grove;
pub mod scene3d;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// The most glass boxes the lens bends at (as glass.js).
pub const MAX_GLASS: usize = 16;

/// What one picture shows.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// Its size in pixels.
    pub width: u32,
    pub height: u32,
    /// Seconds (the sway; 0: still).
    pub time: f32,
    /// Where the light comes from, -1..1 each way (the pointer, a phone's tilt).
    pub tilt: [f32; 2],
    /// The grove's colour, 0..1 each (Phai's emerald: 0.122, 0.541, 0.298).
    pub color: [f32; 3],
    /// Depths of culms, 1 to 8.
    pub layers: u32,
    /// The frosted boxes: x, y, width, height in this picture's pixels, and their corners' radius.
    pub glass: Vec<([f32; 4], f32)>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    res: [f32; 2],
    t: f32,
    n: f32,
    tilt: [f32; 2],
    layers: f32,
    pad: f32,
    tint: [f32; 4],
    rect: [[f32; 4]; MAX_GLASS],
    rad: [[f32; 4]; MAX_GLASS / 4],
}

/// The card, its program and a picture to draw into.
pub struct Glass {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind: wgpu::BindGroup,
    /// The picture and the buffer it is read back through, for its size.
    target: Option<(u32, u32, wgpu::Texture, wgpu::Buffer)>,
    /// The card's name and its kind (for the status bar, for checking).
    pub adapter: String,
}

/// The program's one card: made the first time it is asked for, None for good when there is none
/// or it failed. A static, never dropped: a program ending lets the card go with the process
/// (dropped from a thread's storage at exit, wgpu's own storage is already gone).
static CARD: std::sync::Mutex<Option<Option<Glass>>> = std::sync::Mutex::new(None);

/// The scene drawn by the program's card (Windows' forms and Phai OS's share it): RGBA, or None -
/// no card, or one that failed (not asked again).
pub fn draw(scene: &Scene) -> Option<Vec<u8>> {
    let mut card = CARD.lock().unwrap_or_else(|e| e.into_inner());
    let glass = card.get_or_insert_with(Glass::new).as_mut()?;
    let px = glass.draw(scene);
    if px.is_none() {
        *card = Some(None);
    }
    px
}

/// The card the program draws with, by name, if it has one.
pub fn card() -> Option<String> {
    let mut card = CARD.lock().unwrap_or_else(|e| e.into_inner());
    card.get_or_insert_with(Glass::new).as_ref().map(|g| g.adapter.clone())
}

/// A future run to its end here: wgpu's on a desktop answer at once or after `poll`.
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    let start = std::time::Instant::now();
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        if start.elapsed() > std::time::Duration::from_secs(10) {
            // never for ever: the caller is a window's painting
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        std::thread::yield_now();
    }
}

/// The machine's graphics card opened: its device, its queue, its name and kind, its limits - or
/// None: `PHAI_GPU=off`, no card, a driver that will not, or only the CPU pretending to be a card
/// (no faster than the CPU's own drawing; `PHAI_GPU=any` takes it anyway, to try the card's path
/// on a machine without one, as a VM). `full`: as much as the card can (large screens), else the
/// least every card has; and with it 32-bit float pictures blended, where the card can.
pub(crate) fn open_card(full: bool) -> Option<(wgpu::Device, wgpu::Queue, String, wgpu::Limits, bool)> {
    let want = std::env::var("PHAI_GPU").unwrap_or_default();
    if want.eq_ignore_ascii_case("off") {
        return None;
    }
    // only the card's own Vulkan driver loaded; none at all where no card has one (card.rs)
    if !card::prepare() {
        return None;
    }
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::LowPower, force_fallback_adapter: false, compatible_surface: None, ..Default::default() })).ok()?;
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu && !want.eq_ignore_ascii_case("any") {
        return None;
    }
    let limits = if full { adapter.limits() } else { wgpu::Limits::downlevel_defaults() };
    let f32_blend = full && adapter.features().contains(wgpu::Features::FLOAT32_BLENDABLE);
    let required_features = if f32_blend { wgpu::Features::FLOAT32_BLENDABLE } else { wgpu::Features::empty() };
    let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: Some("phai-gpu"), required_features, required_limits: limits.clone(), ..Default::default() })).ok()?;
    Some((device, queue, format!("{} ({:?})", info.name, info.backend), limits, f32_blend))
}

impl Glass {
    /// The card ready to draw glass, or None (no card, or a driver that will not).
    /// `PHAI_GPU=off` turns it off (the CPU's grove, as on a machine without one).
    pub fn new() -> Option<Glass> {
        let (device, queue, adapter, _, _) = open_card(false)?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("glass"), source: wgpu::ShaderSource::Wgsl(include_str!("glass.wgsl").into()) });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glass"),
            layout: None,
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor { label: Some("glass uniforms"), size: std::mem::size_of::<Uniforms>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipeline.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }] });
        Some(Glass { device, queue, pipeline, uniforms, bind, target: None, adapter })
    }

    /// The scene drawn: RGBA, row by row, `width` x `height`, every pixel opaque. None if the card
    /// failed (it is then not to be asked again).
    pub fn draw(&mut self, s: &Scene) -> Option<Vec<u8>> {
        let (w, h) = (s.width.clamp(1, 8192), s.height.clamp(1, 8192));
        // rows read back are whole multiples of 256 bytes
        let row = (w * 4).div_ceil(256) * 256;
        if self.target.as_ref().is_none_or(|t| (t.0, t.1) != (w, h)) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("glass picture"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let read = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("glass read"), size: (row * h) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.target = Some((w, h, texture, read));
        }
        let (_, _, texture, read) = self.target.as_ref()?;
        let mut u = Uniforms { res: [w as f32, h as f32], t: s.time, n: 0.0, tilt: s.tilt, layers: s.layers.clamp(1, 8) as f32, pad: 0.0, tint: [s.color[0] / 0.122, s.color[1] / 0.541, s.color[2] / 0.298, 1.0], rect: [[0.0; 4]; MAX_GLASS], rad: [[0.0; 4]; MAX_GLASS / 4] };
        for (i, (r, k)) in s.glass.iter().filter(|(r, _)| r[2] >= 8.0 && r[3] >= 8.0).take(MAX_GLASS).enumerate() {
            u.rect[i] = *r;
            u.rad[i / 4][i % 4] = k.min(r[2] / 2.0).min(r[3] / 2.0).max(0.0);
            u.n = (i + 1) as f32;
        }
        self.queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("glass") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("glass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: read, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        let slice = read.slice(..);
        let done = std::sync::Arc::new(std::sync::Mutex::new(None));
        let d = done.clone();
        slice.map_async(wgpu::MapMode::Read, move |r| *d.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.is_ok()));
        self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(5)) }).ok()?;
        if *done.lock().unwrap_or_else(|e| e.into_inner()) != Some(true) {
            return None;
        }
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = slice.get_mapped_range().ok()?;
            for y in 0..h as usize {
                out.extend_from_slice(&data[y * row as usize..y * row as usize + w as usize * 4]);
            }
        }
        read.unmap();
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a machine with a card: the grove drawn, green and not one colour; the theme's colour
    /// turns it; a glass box bends the light at its edge and lights its rim. Without one: None,
    /// and nothing more to check here (the CPU's grove is phai-theme's).
    #[test]
    fn the_card_draws_the_grove_and_the_glass() {
        let Some(mut g) = Glass::new() else {
            eprintln!("no graphics card: the CPU's grove stands");
            return;
        };
        let mut s = Scene { width: 320, height: 200, time: 0.0, tilt: [0.0, 0.0], color: [0.122, 0.541, 0.298], layers: 4, glass: vec![] };
        let px = g.draw(&s).expect("drawn");
        assert_eq!(px.len(), 320 * 200 * 4);
        let at = |px: &[u8], x: usize, y: usize| {
            let i = (y * 320 + x) * 4;
            (px[i] as i32, px[i + 1] as i32, px[i + 2] as i32)
        };
        let greens = (0..320).filter(|x| {
            let c = at(&px, *x, 100);
            c.1 > c.0 && c.1 >= c.2
        });
        assert!(greens.count() > 200, "green light: {}", g.adapter);
        let mut shades: Vec<_> = (0..320).map(|x| at(&px, x, 100)).collect();
        shades.dedup();
        assert!(shades.len() > 20, "culms in it");
        // blue light for a blue grove
        s.color = [0.145, 0.388, 0.922];
        let blue = g.draw(&s).unwrap();
        let c = at(&blue, 160, 20);
        assert!(c.2 > c.1, "{c:?}");
        // a glass box: its rim lit, the light bent inside it
        s.color = [0.122, 0.541, 0.298];
        s.glass = vec![([40.0, 40.0, 200.0, 120.0], 14.0)];
        let lens = g.draw(&s).unwrap();
        let top = at(&lens, 140, 41);
        let plain = at(&px, 140, 41);
        assert!(top.0 + top.1 + top.2 > plain.0 + plain.1 + plain.2 + 30, "a rim of light: {top:?} over {plain:?}");
        assert_ne!(at(&lens, 45, 100), at(&px, 45, 100), "bent near its edge");
        assert_eq!(at(&lens, 300, 190), at(&px, 300, 190), "outside it, as it was");
        // the sway moves it; the same time, the same picture
        s.glass.clear();
        s.time = 3.0;
        assert_ne!(g.draw(&s).unwrap(), px);
        s.time = 0.0;
        assert_eq!(g.draw(&s).unwrap(), px);
    }
}

#[cfg(test)]
mod picture {
    /// The card's picture for looking at: `cargo test -p phai-gpu -- --ignored --nocapture picture`
    /// writes target/glass-gpu.ppm and says which card drew it.
    #[test]
    #[ignore]
    fn picture() {
        let mut g = super::Glass::new().expect("a card");
        println!("card: {}", g.adapter);
        let s = super::Scene { width: 640, height: 400, time: 1.0, tilt: [0.0, 0.0], color: [0.122, 0.541, 0.298], layers: 4, glass: vec![([60.0, 60.0, 300.0, 220.0], 18.0)] };
        let px = g.draw(&s).unwrap();
        let mut ppm = format!("P6 640 400 255\n").into_bytes();
        for p in px.chunks(4) {
            ppm.extend_from_slice(&p[..3]);
        }
        std::fs::write(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/glass-gpu.ppm"), ppm).unwrap();
    }
}
