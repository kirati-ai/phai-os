//! 3D scene rendering on the graphics card via `wgpu` using `phai-3d`'s `scene.wgsl` shader
//! (docs/3d-blueprint.md, phase 3D-2).
//!
//! Draws indexed meshes with a `Depth32Float` depth buffer, backface culling, directional +
//! ambient lighting, and optional RGBA textures into a straight RGBA pixel buffer (`width * height * 4`).
//! Returns `None` when no graphics card is available (or `PHAI_GPU=off`), letting callers fall
//! back to `phai-3d`'s CPU rasterizer.

use wgpu::util::DeviceExt;

use crate::{block_on, open_card};

/// One vertex uploaded to the GPU (matches `VsIn` in `phai-3d/src/scene.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    mvp: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    base_color: [f32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    ambient: [f32; 4],
    eye: [f32; 4],
}

/// One mesh draw call.
#[derive(Clone, Debug)]
pub struct GpuDraw {
    pub vertices: Vec<GpuVertex>,
    pub indices: Vec<u32>,
    pub mvp: [[f32; 4]; 4],
    pub model: [[f32; 4]; 4],
    pub base_color: [f32; 4],
    /// Optional straight RGBA texture `(width, height, pixels)`.
    pub texture: Option<(u32, u32, Vec<u8>)>,
}

/// One 3D frame to render on the GPU.
#[derive(Clone, Debug)]
pub struct GpuScene {
    pub width: u32,
    pub height: u32,
    pub background: [f32; 4],
    /// `(r, g, b, intensity)`
    pub ambient: [f32; 4],
    /// Direction the light shines along (`xyz`).
    pub light_dir: [f32; 4],
    /// `(r, g, b, intensity)`
    pub light_color: [f32; 4],
    pub eye: [f32; 4],
    pub draws: Vec<GpuDraw>,
}

/// Reusable GPU pipeline for `phai-3d` scenes.
pub struct Renderer3d {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white_view: wgpu::TextureView,
    target: Option<(u32, u32, wgpu::Texture, wgpu::TextureView, wgpu::TextureView, wgpu::Buffer)>,
    pub adapter: String,
}

static RENDERER: std::sync::Mutex<Option<Option<Renderer3d>>> = std::sync::Mutex::new(None);

/// Renders a 3D scene using the process's shared GPU device. Returns `None` if no card is usable.
pub fn draw(scene: &GpuScene) -> Option<Vec<u8>> {
    let mut slot = RENDERER.lock().unwrap_or_else(|e| e.into_inner());
    let renderer = slot.get_or_insert_with(Renderer3d::new).as_mut()?;
    let px = renderer.draw(scene);
    if px.is_none() {
        *slot = Some(None);
    }
    px
}

/// Name of the graphics adapter used by `Renderer3d`, if available.
pub fn card() -> Option<String> {
    let mut slot = RENDERER.lock().unwrap_or_else(|e| e.into_inner());
    slot.get_or_insert_with(Renderer3d::new)
        .as_ref()
        .map(|r| r.adapter.clone())
}

impl Renderer3d {
    /// Opens the graphics card and builds the `scene.wgsl` pipeline.
    pub fn new() -> Option<Self> {
        let (device, queue, adapter, _limits, _f32) = open_card(false)?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("phai-3d scene.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../phai-3d/src/scene.wgsl").into()),
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("phai-3d bind layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("phai-3d pipeline layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("phai-3d pipeline"),
            layout: Some(&pipe_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 12, shader_location: 1 },
                        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 24, shader_location: 2 },
                    ],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });

        // 1x1 white fallback texture for untextured meshes.
        let white = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("phai-3d white"),
                size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &[255, 255, 255, 255],
        );
        let white_view = white.create_view(&wgpu::TextureViewDescriptor::default());

        Some(Self {
            device,
            queue,
            pipeline,
            bind_layout,
            sampler,
            white_view,
            target: None,
            adapter,
        })
    }

    fn ensure_target(&mut self, w: u32, h: u32) {
        if let Some((tw, th, _, _, _, _)) = &self.target {
            if *tw == w && *th == h {
                return;
            }
        }
        let color_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("phai-3d color"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let depth_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("phai-3d depth"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let padded = padded_row(w);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("phai-3d readback"),
            size: padded as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.target = Some((w, h, color_tex, color_view, depth_view, readback));
    }

    /// Renders `scene` and reads back straight RGBA pixels (`width * height * 4`).
    pub fn draw(&mut self, scene: &GpuScene) -> Option<Vec<u8>> {
        if scene.width == 0 || scene.height == 0 {
            return Some(Vec::new());
        }
        let (w, h) = (scene.width, scene.height);
        self.ensure_target(w, h);
        let (_, _, color_tex, color_view, depth_view, readback) = self.target.as_ref()?;

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("phai-3d encoder"),
        });

        // Pre-upload draw buffers/bind groups so they live for the render pass.
        struct Prepared {
            vbuf: wgpu::Buffer,
            ibuf: wgpu::Buffer,
            count: u32,
            bind: wgpu::BindGroup,
        }
        let mut prepared = Vec::with_capacity(scene.draws.len());
        for d in &scene.draws {
            if d.vertices.is_empty() || d.indices.is_empty() {
                continue;
            }
            let u = Uniforms {
                mvp: d.mvp,
                model: d.model,
                base_color: d.base_color,
                light_dir: scene.light_dir,
                light_color: scene.light_color,
                ambient: scene.ambient,
                eye: scene.eye,
            };
            let ubuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("phai-3d uniforms"),
                contents: bytemuck::bytes_of(&u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let tex_view = if let Some((tw, th, px)) = &d.texture {
                if *tw > 0 && *th > 0 && px.len() == (*tw as usize * *th as usize * 4) {
                    let t = self.device.create_texture_with_data(
                        &self.queue,
                        &wgpu::TextureDescriptor {
                            label: Some("phai-3d tex"),
                            size: wgpu::Extent3d { width: *tw, height: *th, depth_or_array_layers: 1 },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: wgpu::TextureFormat::Rgba8Unorm,
                            usage: wgpu::TextureUsages::TEXTURE_BINDING,
                            view_formats: &[],
                        },
                        wgpu::util::TextureDataOrder::LayerMajor,
                        px,
                    );
                    Some(t.create_view(&wgpu::TextureViewDescriptor::default()))
                } else {
                    None
                }
            } else {
                None
            };
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("phai-3d bind"),
                layout: &self.bind_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(tex_view.as_ref().unwrap_or(&self.white_view)),
                    },
                ],
            });
            let vbuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("phai-3d vbuf"),
                contents: bytemuck::cast_slice(&d.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let ibuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("phai-3d ibuf"),
                contents: bytemuck::cast_slice(&d.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            prepared.push(Prepared { vbuf, ibuf, count: d.indices.len() as u32, bind });
        }

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("phai-3d pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: scene.background[0] as f64,
                            g: scene.background[1] as f64,
                            b: scene.background[2] as f64,
                            a: scene.background[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            for p in &prepared {
                pass.set_bind_group(0, &p.bind, &[]);
                pass.set_vertex_buffer(0, p.vbuf.slice(..));
                pass.set_index_buffer(p.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..p.count, 0, 0..1);
            }
        }

        let padded = padded_row(w);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );

        let submit = self.queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submit),
            timeout: Some(std::time::Duration::from_secs(5)),
        });
        let _ = block_on(async { rx.recv().ok() })?;

        let data = slice.get_mapped_range().ok()?;
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        let row = w as usize * 4;
        for y in 0..h as usize {
            let start = y * padded as usize;
            out.extend_from_slice(&data[start..start + row]);
        }
        drop(data);
        readback.unmap();
        Some(out)
    }
}

fn padded_row(w: u32) -> u32 {
    let raw = w * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    (raw + align - 1) & !(align - 1)
}
