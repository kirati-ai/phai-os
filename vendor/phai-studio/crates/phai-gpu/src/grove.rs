//! The bamboo grove in the wind put together by the graphics card: phai-os's login curtain
//! (phai-os's bamboo.rs, `Grove::compose`, lifted; the owner, 2026-12-11: the card on both editions).
//! The CPU makes the grove's parts once (the sky, each culm and its leaves in a strip of its own,
//! the beams, the darkened edges) and, each moment, where the wind has everything (each culm's push,
//! the lights, glints and bubbles, the beams' drift); the card lays them together in the CPU's order
//! and gives the screen's pixels back, 0x00RRGGBB as the CPU's grove. `grove.wgsl`.
//!
//! [`Grove::new`] is None where there is no card (or it cannot hold the parts): the CPU's bands then.

/// One culm and its leaves, drawn once: `width` x the screen's height, premultiplied RGBA, row by
/// row; its left edge at `x` on the screen.
pub struct Strip {
    pub x: i32,
    pub width: u32,
    pub px: Vec<[u8; 4]>,
}

/// The grove's parts, as the CPU made them.
pub struct Parts<'a> {
    pub width: u32,
    pub height: u32,
    /// 0x00RRGGBB.
    pub sky: &'a [u32],
    /// Back to front.
    pub strips: Vec<Strip>,
    /// The beams' light, 0..255 of `beam_max`.
    pub beams: &'a [u8],
    pub beam_max: f32,
    /// The edges' darkening, 0..255 of 1.
    pub vignette: &'a [u8],
    /// The beams go in after this culm (the last far one).
    pub beams_after: Option<usize>,
}

/// Light added to the grove (colours 0..255, `a` how much).
#[derive(Clone, Copy, Debug)]
pub enum Light {
    /// A soft disc.
    Disc { x: f32, y: f32, r: f32, col: [f32; 3], a: f32, soft: f32 },
    /// One pixel.
    Px { x: i32, y: i32, col: [f32; 3], a: f32 },
}

/// Where the wind has the grove at one moment.
pub struct Moment<'a> {
    /// Each culm's push at its top, in pixels.
    pub blows: &'a [f32],
    /// The lights behind the culms.
    pub back: &'a [Light],
    /// Each culm's glints, laid just after it.
    pub glints: &'a [Vec<Light>],
    /// The bubbles, in front of everything.
    pub front: &'a [Light],
    /// The beams' drift.
    pub shift: i32,
}

/// The most culms (the uniform's table).
pub const MAX_CULMS: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    size: [f32; 4],
    culm: [[f32; 4]; MAX_CULMS],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LightData {
    at: [f32; 4],
    col: [f32; 4],
    kind: f32,
}

impl From<&Light> for LightData {
    fn from(l: &Light) -> LightData {
        match *l {
            Light::Disc { x, y, r, col, a, soft } => LightData { at: [x, y, r, soft], col: [col[0], col[1], col[2], a], kind: 0.0 },
            Light::Px { x, y, col, a } => LightData { at: [x as f32, y as f32, 0.0, 0.0], col: [col[0], col[1], col[2], a], kind: 1.0 },
        }
    }
}

/// The grove's parts on the card, ready for each moment.
pub struct Grove {
    device: wgpu::Device,
    queue: wgpu::Queue,
    w: u32,
    h: u32,
    beam_max: f32,
    beams_after: Option<usize>,
    strips: Vec<(i32, u32, wgpu::BindGroup)>,
    uniforms: wgpu::Buffer,
    scene: wgpu::BindGroup,
    last: wgpu::BindGroup,
    sky: wgpu::RenderPipeline,
    beams: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
    culm: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    accum: wgpu::Texture,
    out: wgpu::Texture,
    read: wgpu::Buffer,
    lights: Option<(wgpu::Buffer, usize)>,
    /// The frost's passes, made the first time a frost is asked for ([`Grove::frame_frosted`]).
    frost: Option<Frost>,
    /// The card's name and its kind.
    pub adapter: String,
}

/// The frost under a glass card, made on the card from the grove's picture (`grove_frost.wgsl`).
struct Frost {
    /// Into the quarter size; along and across (three times); up into `out`.
    down: (wgpu::RenderPipeline, wgpu::BindGroup),
    along: (wgpu::RenderPipeline, wgpu::BindGroup),
    across: (wgpu::RenderPipeline, wgpu::BindGroup),
    up: (wgpu::RenderPipeline, wgpu::BindGroup),
    /// The two quarter-size pictures the passes go between, and the frost at full size.
    small: [wgpu::Texture; 2],
    out: wgpu::Texture,
    read: wgpu::Buffer,
}

fn texture(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, w: u32, h: u32, format: wgpu::TextureFormat, bytes: &[u8], per_px: u32) -> wgpu::Texture {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &t, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * per_px), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    t
}

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: false }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

fn view(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor::default())
}

impl Grove {
    /// The parts put on the card, or None: no card (`PHAI_GPU=off`, none, only the CPU pretending
    /// to be one), a screen or a strip larger than it holds, more than [`MAX_CULMS`] culms, or parts
    /// that do not fit together.
    pub fn new(p: &Parts) -> Option<Grove> {
        let (w, h) = (p.width, p.height);
        let n = (w as usize).checked_mul(h as usize)?;
        if w == 0 || h == 0 || p.sky.len() != n || p.beams.len() != n || p.vignette.len() != n || p.strips.len() > MAX_CULMS {
            return None;
        }
        if p.strips.iter().any(|s| s.width == 0 || s.px.len() != s.width as usize * h as usize) {
            return None;
        }
        let (device, queue, adapter, limits, f32_blend) = crate::open_card(true)?;
        // put together in 32-bit floats where the card blends them (the CPU's own, to the last
        // step of 255); 16-bit elsewhere (now and then one step apart)
        let together = if f32_blend { wgpu::TextureFormat::Rgba32Float } else { wgpu::TextureFormat::Rgba16Float };
        let most = limits.max_texture_dimension_2d;
        if w > most || h > most || p.strips.iter().any(|s| s.width > most) {
            return None;
        }
        let rgba = wgpu::TextureFormat::Rgba8Unorm;
        let sky: Vec<u8> = p.sky.iter().flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]).collect();
        let sky = texture(&device, &queue, "grove sky", w, h, rgba, &sky, 4);
        let beams = texture(&device, &queue, "grove beams", w, h, wgpu::TextureFormat::R8Unorm, p.beams, 1);
        let vignette = texture(&device, &queue, "grove edges", w, h, wgpu::TextureFormat::R8Unorm, p.vignette, 1);
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor { label: Some("grove uniforms"), size: std::mem::size_of::<Uniforms>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let uniform_entry = wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("grove scene"), entries: &[uniform_entry, tex_entry(1), tex_entry(2)] });
        let strip_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("grove strip"), entries: &[tex_entry(0)] });
        let accum = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("grove together"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: together,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let out = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("grove picture"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            // read by the frost's passes too
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grove scene"),
            layout: &scene_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view(&sky)) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&view(&beams)) },
            ],
        });
        let last = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("grove last"),
            layout: &scene_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view(&vignette)) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&view(&accum)) },
            ],
        });
        let strips = p
            .strips
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let t = texture(&device, &queue, &format!("culm {i}"), s.width, h, rgba, bytemuck::cast_slice(&s.px), 4);
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("grove culm"), layout: &strip_layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view(&t)) }] });
                (s.x, s.width, bg)
            })
            .collect();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("grove"), source: wgpu::ShaderSource::Wgsl(include_str!("grove.wgsl").into()) });
        let last_module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("grove last"), source: wgpu::ShaderSource::Wgsl(include_str!("grove_final.wgsl").into()) });
        let scene_only = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&scene_layout)], immediate_size: 0 });
        let with_strip = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&scene_layout), Some(&strip_layout)], immediate_size: 0 });
        let add = wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } };
        let over = wgpu::BlendState { color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add }, alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::Zero, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add } };
        let lights_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LightData>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 0, shader_location: 0 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 16, shader_location: 1 },
                wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32, offset: 32, shader_location: 2 },
            ],
        };
        let pipe = |label: &str, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, vs: &str, fs: &str, blend: Option<wgpu::BlendState>, format: wgpu::TextureFormat, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState { module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })] }),
                multiview_mask: None,
                cache: None,
            })
        };
        let f16 = together;
        let sky_pipe = pipe("grove sky", &scene_only, &module, "vs_full", "fs_sky", None, f16, &[]);
        let beams_pipe = pipe("grove beams", &scene_only, &module, "vs_full", "fs_beams", Some(add), f16, &[]);
        let light = pipe("grove lights", &scene_only, &module, "vs_light", "fs_light", Some(add), f16, &[Some(lights_layout)]);
        let culm = pipe("grove culms", &with_strip, &module, "vs_culm", "fs_culm", Some(over), f16, &[]);
        let finish = pipe("grove last", &scene_only, &last_module, "vs_full", "fs_final", None, wgpu::TextureFormat::Bgra8Unorm, &[]);
        let row = (w * 4).div_ceil(256) * 256;
        let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("grove read"), size: (row * h) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        Some(Grove { device, queue, w, h, beam_max: p.beam_max, beams_after: p.beams_after, strips, uniforms, scene, last, sky: sky_pipe, beams: beams_pipe, light, culm, finish, accum, out, read, lights: None, frost: None, adapter })
    }

    /// Its size, as made.
    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    /// The grove at moment `m`: 0x00RRGGBB, row by row, or None if the card failed (not to be
    /// asked again) or `m` does not fit the parts (as many pushes and glints as culms).
    pub fn frame(&mut self, m: &Moment) -> Option<Vec<u32>> {
        self.draw(m, false).map(|(px, _)| px)
    }

    /// The grove at moment `m` and the frost of it for the glass over it (phai-os bamboo.rs
    /// `frost`: a quarter of the size, a box of 9 three times each way, enlarged smoothly with
    /// 40 of 256 of the sharp grove; 0xFFRRGGBB), the frost made on the card from the picture
    /// still there and both read back together: the processor's frost cost more than the whole
    /// grove on the card (2560 x 1600: 29 ms a frame against 14; phai-os, 2026-12-11).
    pub fn frame_frosted(&mut self, m: &Moment) -> Option<(Vec<u32>, Vec<u32>)> {
        self.draw(m, true).and_then(|(px, f)| Some((px, f?)))
    }

    /// The frost's passes on the card, made once.
    fn frost_parts(&mut self) -> &Frost {
        let (w, h) = (self.w, self.h);
        let device = &self.device;
        self.frost.get_or_insert_with(|| {
            let (qw, qh) = ((w / 4).max(2), (h / 4).max(2));
            let made = |label: &str, w: u32, h: u32, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
                device.create_texture(&wgpu::TextureDescriptor { label: Some(label), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format, usage, view_formats: &[] })
            };
            let quarter = wgpu::TextureFormat::Rgba16Float;
            let both = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
            let small = [made("frost quarter", qw, qh, quarter, both), made("frost quarter 2", qw, qh, quarter, both)];
            let out = made("frost", w, h, wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("frost"), entries: &[tex_entry(0), tex_entry(1)] });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("frost"), source: wgpu::ShaderSource::Wgsl(include_str!("grove_frost.wgsl").into()) });
            let pipe = |fs: &str, format: wgpu::TextureFormat| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(fs),
                    layout: Some(&pl),
                    vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_full"), compilation_options: Default::default(), buffers: &[] },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })] }),
                    multiview_mask: None,
                    cache: None,
                })
            };
            let bind = |x: &wgpu::Texture, y: &wgpu::Texture| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("frost"),
                    layout: &layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view(x)) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view(y)) }],
                })
            };
            let row = (w * 4).div_ceil(256) * 256;
            let read = device.create_buffer(&wgpu::BufferDescriptor { label: Some("frost read"), size: (row * h) as u64, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            Frost {
                down: (pipe("fs_down", quarter), bind(&self.out, &self.out)),
                along: (pipe("fs_along", quarter), bind(&small[0], &small[0])),
                across: (pipe("fs_across", quarter), bind(&small[1], &small[1])),
                up: (pipe("fs_up", wgpu::TextureFormat::Bgra8Unorm), bind(&self.out, &small[0])),
                small,
                out,
                read,
            }
        })
    }

    fn draw(&mut self, m: &Moment, frosted: bool) -> Option<(Vec<u32>, Option<Vec<u32>>)> {
        let n = self.strips.len();
        if m.blows.len() != n || m.glints.len() != n {
            return None;
        }
        let (w, h) = (self.w, self.h);
        let mut u = Uniforms { size: [w as f32, h as f32, m.shift as f32, self.beam_max], culm: [[0.0; 4]; MAX_CULMS] };
        for (i, (x, sw, _)) in self.strips.iter().enumerate() {
            let blow = if m.blows[i].is_finite() { m.blows[i] } else { 0.0 };
            u.culm[i] = [*x as f32, *sw as f32, blow, 0.0];
        }
        self.queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
        // every light of the moment in one buffer, in the order they are laid: behind, each culm's
        // glints, the bubbles
        let mut data: Vec<LightData> = m.back.iter().map(LightData::from).collect();
        let mut ranges = Vec::with_capacity(n);
        for g in m.glints {
            let a = data.len() as u32;
            data.extend(g.iter().map(LightData::from));
            ranges.push(a..data.len() as u32);
        }
        let front = data.len() as u32;
        data.extend(m.front.iter().map(LightData::from));
        let all = data.len() as u32;
        if !data.is_empty() {
            if self.lights.as_ref().is_none_or(|(_, cap)| *cap < data.len()) {
                let cap = data.len().next_power_of_two().max(256);
                let b = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("grove lights"), size: (cap * std::mem::size_of::<LightData>()) as u64, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                self.lights = Some((b, cap));
            }
            let (b, _) = self.lights.as_ref()?;
            self.queue.write_buffer(b, 0, bytemuck::cast_slice(&data));
        }
        let accum = view(&self.accum);
        let out = view(&self.out);
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("grove") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("grove together"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &accum, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &self.scene, &[]);
            pass.set_pipeline(&self.sky);
            pass.draw(0..3, 0..1);
            let lights = self.lights.as_ref().map(|(b, _)| b);
            let draw_lights = |pass: &mut wgpu::RenderPass, r: std::ops::Range<u32>| {
                if let (Some(b), false) = (lights, r.is_empty()) {
                    pass.set_pipeline(&self.light);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..6, r);
                }
            };
            draw_lights(&mut pass, 0..m.back.len() as u32);
            for (i, (_, _, bg)) in self.strips.iter().enumerate() {
                pass.set_pipeline(&self.culm);
                pass.set_bind_group(1, bg, &[]);
                pass.draw(0..6, i as u32..i as u32 + 1);
                draw_lights(&mut pass, ranges[i].clone());
                if Some(i) == self.beams_after {
                    pass.set_pipeline(&self.beams);
                    pass.draw(0..3, 0..1);
                }
            }
            draw_lights(&mut pass, front..all);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("grove last"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &out, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.finish);
            pass.set_bind_group(0, &self.last, &[]);
            pass.draw(0..3, 0..1);
        }
        let row = (w * 4).div_ceil(256) * 256;
        let frost = if frosted {
            self.frost_parts();
            let f = self.frost.as_ref()?;
            // down into the first quarter; along into the second, across back, three times; up
            let pass_into = |enc: &mut wgpu::CommandEncoder, target: &wgpu::Texture, (pipe, bind): &(wgpu::RenderPipeline, wgpu::BindGroup)| {
                let v = view(target);
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("frost"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &v, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, bind, &[]);
                pass.draw(0..3, 0..1);
            };
            pass_into(&mut enc, &f.small[0], &f.down);
            for _ in 0..3 {
                pass_into(&mut enc, &f.small[1], &f.along);
                pass_into(&mut enc, &f.small[0], &f.across);
            }
            pass_into(&mut enc, &f.out, &f.up);
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: &f.out, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo { buffer: &f.read, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            Some(&f.read)
        } else {
            None
        };
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &self.out, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &self.read, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        self.queue.submit([enc.finish()]);
        // both pictures read back after one wait
        let bufs: Vec<&wgpu::Buffer> = std::iter::once(&self.read).chain(frost).collect();
        let done = std::sync::Arc::new(std::sync::Mutex::new(vec![false; bufs.len()]));
        for (i, b) in bufs.iter().enumerate() {
            let d = done.clone();
            b.slice(..).map_async(wgpu::MapMode::Read, move |r| d.lock().unwrap_or_else(|e| e.into_inner())[i] = r.is_ok());
        }
        let waited = self.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(5)) }).is_ok();
        let mapped = done.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let all = waited && mapped.iter().all(|&m| m);
        let read = |b: &wgpu::Buffer, alpha: u8| -> Option<Vec<u32>> {
            let mut px = Vec::with_capacity((w * h) as usize);
            {
                let data = b.slice(..).get_mapped_range().ok()?;
                for y in 0..h as usize {
                    let r = &data[y * row as usize..y * row as usize + w as usize * 4];
                    // B, G, R, A in memory: 0xAARRGGBB
                    px.extend(r.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], alpha])));
                }
            }
            Some(px)
        };
        // the grove 0x00RRGGBB as before; the frost opaque, as the processor's
        let got = if all { read(bufs[0], 0).map(|g| (g, bufs.get(1).and_then(|f| read(f, 0xFF)))) } else { None };
        // only what was mapped is let go (a buffer never mapped cannot be)
        for (b, m) in bufs.iter().zip(mapped) {
            if m {
                b.unmap();
            }
        }
        got.filter(|(_, f)| f.is_some() == frosted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// phai-os bamboo.rs `frost` (with canvas.rs `blur`), the processor's, as the card's reference.
    fn frost_by_cpu(wall: &[u32], w: usize, h: usize) -> Vec<u32> {
        let (qw, qh) = ((w / 4).max(2), (h / 4).max(2));
        let ch = |p: u32, k: u32| (p >> (8 * k)) & 0xFF;
        let mut small = vec![0u32; qw * qh];
        for y in 0..qh {
            for x in 0..qw {
                let mut acc = [0u32; 3];
                for dy in 0..4 {
                    for dx in 0..4 {
                        let p = wall[((y * 4 + dy).min(h - 1)) * w + (x * 4 + dx).min(w - 1)];
                        for (k, a) in acc.iter_mut().enumerate() {
                            *a += ch(p, 2 - k as u32);
                        }
                    }
                }
                small[y * qw + x] = (acc[0] / 16) << 16 | (acc[1] / 16) << 8 | acc[2] / 16;
            }
        }
        for _ in 0..3 {
            for horizontal in [true, false] {
                let src = small.clone();
                let (n, lines) = if horizontal { (qw, qh) } else { (qh, qw) };
                for line in 0..lines {
                    for k in 0..n {
                        let mut acc = [0u32; 3];
                        for d in -4i32..=4 {
                            let j = (k as i32 + d).clamp(0, n as i32 - 1) as usize;
                            let p = if horizontal { src[line * qw + j] } else { src[j * qw + line] };
                            for (c, a) in acc.iter_mut().enumerate() {
                                *a += ch(p, 2 - c as u32);
                            }
                        }
                        let at = if horizontal { line * qw + k } else { k * qw + line };
                        small[at] = (acc[0] / 9) << 16 | (acc[1] / 9) << 8 | acc[2] / 9;
                    }
                }
            }
        }
        let mut out = vec![0u32; w * h];
        for y in 0..h {
            let fy = ((y as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, (qh - 1) as f32);
            let (y0, ty) = (fy as usize, fy.fract());
            let y1 = (y0 + 1).min(qh - 1);
            for x in 0..w {
                let fx = ((x as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, (qw - 1) as f32);
                let (x0, tx) = (fx as usize, fx.fract());
                let x1 = (x0 + 1).min(qw - 1);
                let p = wall[y * w + x];
                let one = |k: u32| {
                    let g = |q: u32| ch(q, k) as f32;
                    let top = g(small[y0 * qw + x0]) * (1.0 - tx) + g(small[y0 * qw + x1]) * tx;
                    let bot = g(small[y1 * qw + x0]) * (1.0 - tx) + g(small[y1 * qw + x1]) * tx;
                    ((ch(p, k) as f32 * 40.0 + (top * (1.0 - ty) + bot * ty) * 216.0) / 256.0) as u32
                };
                out[y * w + x] = 0xFF00_0000 | one(2) << 16 | one(1) << 8 | one(0);
            }
        }
        out
    }

    /// A small grove by hand: the sky comes through, a culm covers it and bends with the wind at its
    /// top, its foot staying; a light adds; the beams come after; the edges darken. Without a card:
    /// nothing to check here (phai-os's bamboo.rs checks the card against the CPU's grove).
    #[test]
    fn the_card_lays_the_grove() {
        let (w, h) = (64u32, 40u32);
        let n = (w * h) as usize;
        let sky = vec![0x0010_2030u32; n];
        // a culm 4 wide at x 20, opaque mid-green
        let strip = Strip { x: 20, width: 4, px: vec![[0, 200, 0, 255]; 4 * h as usize] };
        let (beams, vignette) = (vec![0u8; n], vec![255u8; n]);
        let parts = Parts { width: w, height: h, sky: &sky, strips: vec![strip], beams: &beams, beam_max: 0.45, vignette: &vignette, beams_after: Some(0) };
        let Some(mut g) = Grove::new(&parts) else {
            eprintln!("no graphics card: the CPU's grove stands");
            return;
        };
        let at = |px: &[u32], x: u32, y: u32| px[(y * w + x) as usize];
        let still = g.frame(&Moment { blows: &[0.0], back: &[], glints: &[vec![]], front: &[], shift: 0 }).expect("drawn");
        assert_eq!(still.len(), n);
        assert_eq!(at(&still, 5, 5), 0x0010_2030, "the sky: {:06x}", at(&still, 5, 5));
        assert_eq!(at(&still, 21, 5), 0x0000_c800, "the culm: {:06x}", at(&still, 21, 5));
        // pushed 10 to the right at its top: the top moves, the foot stays
        let blown = g.frame(&Moment { blows: &[10.0], back: &[], glints: &[vec![]], front: &[], shift: 0 }).unwrap();
        assert_eq!(at(&blown, 21, 0), 0x0010_2030, "moved from the top");
        assert_eq!(at(&blown, 31, 0), 0x0000_c800, "to 10 further");
        // near the foot (row 28 of 40, above the mist) pushed less than a pixel
        assert_eq!(at(&blown, 22, 28), 0x0000_c800, "the foot stays");
        assert_eq!(at(&blown, 25, 28), 0x0010_2030, "the foot stays");
        // a light adds; the same moment, the same picture
        let lit = Moment { blows: &[0.0], back: &[Light::Px { x: 5, y: 5, col: [255.0, 0.0, 0.0], a: 0.5 }], glints: &[vec![]], front: &[], shift: 0 };
        let p = g.frame(&lit).unwrap();
        assert_eq!(at(&p, 5, 5) >> 16, 0x10 + 127, "{:06x}", at(&p, 5, 5));
        assert_eq!(g.frame(&lit).unwrap(), p);
        // the frost of it, made on the card, the processor's to the step (its reference below)
        let (g2, f) = g.frame_frosted(&lit).expect("frosted");
        assert_eq!(g2, p, "the same grove with its frost");
        let want = frost_by_cpu(&p, w as usize, h as usize);
        let off = f.iter().zip(&want).map(|(a, b)| (0..3).map(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF)).max().unwrap()).max().unwrap();
        assert!(off <= 1, "the card's frost {off} steps from the processor's");
        assert!(f.iter().all(|p| p >> 24 == 0xFF), "opaque");
        // a still grove: no frost asked, the frost's parts not even made yet in a new one
        assert_eq!(g.frame(&lit).unwrap(), p);
        // what if the size is no multiple of 4 and the grove changes everywhere: the edges held,
        // every step of the enlarging, the same as the processor's
        let (w2, h2) = (61u32, 37u32);
        let sky2: Vec<u32> = (0..w2 * h2).map(|i| ((i % w2) * 4) << 16 | ((i / w2) * 6) << 8 | (i * 7 % 256)).collect();
        let n2 = (w2 * h2) as usize;
        let (b2, v2) = (vec![0u8; n2], vec![255u8; n2]);
        let strip2 = Strip { x: 30, width: 3, px: vec![[250, 240, 10, 255]; 3 * h2 as usize] };
        let mut odd = Grove::new(&Parts { width: w2, height: h2, sky: &sky2, strips: vec![strip2], beams: &b2, beam_max: 0.45, vignette: &v2, beams_after: None }).expect("the same card");
        let (p2, f2) = odd.frame_frosted(&Moment { blows: &[3.0], back: &[], glints: &[vec![]], front: &[], shift: 0 }).expect("frosted");
        let want2 = frost_by_cpu(&p2, w2 as usize, h2 as usize);
        let off2 = f2.iter().zip(&want2).map(|(a, b)| (0..3).map(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF)).max().unwrap()).max().unwrap();
        let exact = f2.iter().zip(&want2).filter(|(a, b)| a == b).count();
        eprintln!("frost on {}: {exact} of {n2} pixels the same, at most {off2} step apart", g.adapter);
        assert!(off2 <= 1, "61 x 37: {off2} steps");
        // not as many pushes as culms: refused
        assert!(g.frame(&Moment { blows: &[], back: &[], glints: &[], front: &[], shift: 0 }).is_none());
    }
}
