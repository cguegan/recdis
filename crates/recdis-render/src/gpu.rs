//! Drawing a [`Scene`] with wgpu, into any render pass: a window, an egui
//! paint callback or an offscreen texture.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::scene::{Scene, Vertex};
use crate::view::{View, project};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    centre: [f32; 2],
    metres_per_px: f32,
    px_per_mm: f32,
    viewport: [f32; 2],
    scale: f32,
    srgb_encode: f32,
}

/// One GPU buffer pair: a piece of the scene small enough for the
/// device's largest buffer.
struct Piece {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

struct Mesh {
    pieces: Vec<Piece>,
    origin: recdis_model::mercator::Projected,
}

/// GPU state for drawing a scene.
pub struct ChartRenderer {
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    mesh: Option<Mesh>,
    srgb_encode: bool,
}

impl std::fmt::Debug for ChartRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChartRenderer")
            .field("pieces", &self.mesh.as_ref().map_or(0, |m| m.pieces.len()))
            .finish_non_exhaustive()
    }
}

impl ChartRenderer {
    /// Builds the pipeline for a target format and sample count. A target
    /// that is not sRGB gets sRGB-encoded colours from the shader.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, sample_count: u32) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("recdis chart shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("recdis chart uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("recdis chart bind group layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("recdis chart bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("recdis chart pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2,
            1 => Float32x2,
            2 => Float32,
            3 => Float32x4,
            4 => Float32,
            5 => Float32,
            6 => Float32x3,
            7 => Float32x3
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("recdis chart pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            uniforms,
            bind_group,
            mesh: None,
            srgb_encode: !format.is_srgb(),
        }
    }

    /// Uploads a scene, replacing the previous one.
    pub fn upload(&mut self, device: &wgpu::Device, scene: &Scene) {
        if scene.indices.is_empty() {
            self.mesh = None;
            return;
        }
        let max_bytes = device.limits().max_buffer_size;
        let vertex_size = std::mem::size_of::<Vertex>() as u64;
        let index_room = max_bytes / 4;
        // Indices take up to three per vertex in our meshes; keep both
        // buffers of a piece under the limit.
        #[allow(clippy::cast_possible_truncation)]
        let max_vertices = (max_bytes / vertex_size).min(index_room / 3) as usize;
        let pieces = scene
            .pieces(max_vertices)
            .into_iter()
            .map(|(vr, ir)| {
                #[allow(clippy::cast_possible_truncation)]
                let base = vr.start as u32;
                let local: Vec<u32> = scene.indices[ir].iter().map(|i| i - base).collect();
                let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("recdis chart vertices"),
                    contents: bytemuck::cast_slice(&scene.vertices[vr]),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("recdis chart indices"),
                    contents: bytemuck::cast_slice(&local),
                    usage: wgpu::BufferUsages::INDEX,
                });
                #[allow(clippy::cast_possible_truncation)]
                let count = local.len() as u32;
                Piece {
                    vertices,
                    indices,
                    count,
                }
            })
            .collect();
        self.mesh = Some(Mesh {
            pieces,
            origin: scene.origin,
        });
    }

    /// Writes the view into the uniforms. Call before the render pass.
    pub fn prepare(&self, queue: &wgpu::Queue, view: &View) {
        let c = project(view.centre);
        let o = self.mesh.as_ref().map_or(c, |m| m.origin);
        #[allow(clippy::cast_possible_truncation)]
        let u = Uniforms {
            centre: [(c.x - o.x) as f32, (c.y - o.y) as f32],
            metres_per_px: view.metres_per_px() as f32,
            px_per_mm: view.px_per_mm as f32,
            viewport: [view.width_px as f32, view.height_px as f32],
            scale: view.scale as f32,
            srgb_encode: if self.srgb_encode { 1.0 } else { 0.0 },
        };
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&u));
    }

    /// Draws the uploaded scene into a render pass.
    pub fn paint(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(m) = &self.mesh else { return };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        // Pieces are drawn in scene order, so later items still cover
        // earlier ones.
        for p in &m.pieces {
            pass.set_vertex_buffer(0, p.vertices.slice(..));
            pass.set_index_buffer(p.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..p.count, 0, 0..1);
        }
    }
}
