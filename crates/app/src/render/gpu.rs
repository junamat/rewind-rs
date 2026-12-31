//! Draws a [`Scene`] into a texture, and that texture into the interface.

use super::digits;
use super::shapes::{Body, Picture, Scene, Segment, Shape, Step};
use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu;
use egui_wgpu::{CallbackResources, CallbackTrait, ScreenDescriptor};
use std::num::NonZeroU64;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DISTANCE: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    size: [f32; 2],
    corner: f32,
    to_linear: f32,
    dim: f32,
    blur: f32,
    image_scale: [f32; 2],
}

pub struct SceneCallback {
    pub scene: Scene,
    pub target: wgpu::TextureFormat,
}

impl CallbackTrait for SceneCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let renderer = resources.entry().or_insert_with(|| Renderer::new(device, queue, self.target));
        renderer.draw(device, queue, encoder, &self.scene);
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(renderer) = resources.get::<Renderer>() {
            renderer.copy_to(pass);
        }
    }
}

struct Buffer {
    buffer: wgpu::Buffer,
    label: &'static str,
}

impl Buffer {
    fn new(device: &wgpu::Device, label: &'static str, size: u64) -> Buffer {
        let usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        let descriptor = wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false };
        Buffer { buffer: device.create_buffer(&descriptor), label }
    }

    fn write<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[T]) {
        let bytes: &[u8] = bytemuck::cast_slice(data);
        if bytes.len() as u64 > self.buffer.size() {
            *self = Buffer::new(device, self.label, (bytes.len() as u64).next_power_of_two());
        }
        if !bytes.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytes);
        }
    }
}

/// Textures that depend on the size of the canvas.
struct Canvas {
    size: [u32; 2],
    color: wgpu::TextureView,
    distance: wgpu::TextureView,
    copy_group: wgpu::BindGroup,
    distance_group: wgpu::BindGroup,
}

struct Renderer {
    globals: wgpu::Buffer,
    globals_group: wgpu::BindGroup,
    image_layout: wgpu::BindGroupLayout,
    distance_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    shape_pipeline: wgpu::RenderPipeline,
    segment_pipeline: wgpu::RenderPipeline,
    body_pipeline: wgpu::RenderPipeline,
    background_pipeline: wgpu::RenderPipeline,
    copy_pipeline: wgpu::RenderPipeline,
    digits_group: wgpu::BindGroup,
    picture: Option<(u64, wgpu::BindGroup)>,
    shapes: Buffer,
    segments: Buffer,
    bodies: Buffer,
    canvas: Option<Canvas>,
    to_linear: bool,
}

impl Renderer {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, target: wgpu::TextureFormat) -> Renderer {
        let module = device.create_shader_module(wgpu::include_wgsl!("scene.wgsl"));
        let texture_entry = |binding, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let globals_layout = layout(
            "globals",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(size_of::<Globals>() as u64),
                },
                count: None,
            }],
        );
        let image_layout = layout(
            "image",
            &[
                texture_entry(0, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(2, true),
            ],
        );
        let distance_layout = layout("distance", &[texture_entry(0, false)]);

        let pipeline = |label: &str,
                        vertex: &str,
                        fragment: &str,
                        second: Option<&wgpu::BindGroupLayout>,
                        attributes: Option<(u64, &[wgpu::VertexAttribute])>,
                        format: wgpu::TextureFormat,
                        blend: Option<wgpu::BlendState>| {
            let groups = [Some(&globals_layout), second];
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: if second.is_some() { &groups } else { &groups[..1] },
                immediate_size: 0,
            });
            let buffers = attributes.map(|(array_stride, attributes)| wgpu::VertexBufferLayout {
                array_stride,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: if buffers.is_some() { std::slice::from_ref(&buffers) } else { &[] },
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let smallest = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Min,
        };
        let smallest = Some(wgpu::BlendState { color: smallest, alpha: smallest });
        let shape = Some((size_of::<Shape>() as u64, &Shape::LAYOUT[..]));
        let segment = Some((size_of::<Segment>() as u64, &Segment::LAYOUT[..]));
        let body = Some((size_of::<Body>() as u64, &Body::LAYOUT[..]));
        let images = Some(&image_layout);
        let distances = Some(&distance_layout);

        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let globals_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("smooth"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let digits = upload_digits(device, queue);
        Renderer {
            shape_pipeline: pipeline("shapes", "shape_vertex", "shape_fragment", images, shape, COLOR, over),
            segment_pipeline: pipeline(
                "slider distance",
                "segment_vertex",
                "segment_fragment",
                None,
                segment,
                DISTANCE,
                smallest,
            ),
            body_pipeline: pipeline("slider bodies", "body_vertex", "body_fragment", distances, body, COLOR, over),
            background_pipeline: pipeline(
                "background",
                "screen_vertex",
                "background_fragment",
                images,
                None,
                COLOR,
                None,
            ),
            copy_pipeline: pipeline("copy", "screen_vertex", "copy_fragment", images, None, target, over),
            digits_group: image_group(device, &image_layout, &sampler, &digits, &digits),
            picture: None,
            shapes: Buffer::new(device, "shapes", 64 * 1024),
            segments: Buffer::new(device, "segments", 64 * 1024),
            bodies: Buffer::new(device, "bodies", 4 * 1024),
            canvas: None,
            to_linear: target.is_srgb(),
            globals,
            globals_group,
            image_layout,
            distance_layout,
            sampler,
        }
    }

    fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        scene: &Scene,
    ) {
        if self.canvas.as_ref().is_none_or(|c| c.size != scene.size) {
            self.canvas = Some(self.new_canvas(device, scene.size));
        }
        match &scene.picture {
            Some(picture) if self.picture.as_ref().is_none_or(|p| p.0 != picture.id) => {
                self.picture = Some((picture.id, self.upload_picture(device, queue, picture)));
            }
            None => self.picture = None,
            _ => {}
        }
        self.shapes.write(device, queue, &scene.shapes);
        self.segments.write(device, queue, &scene.segments);
        self.bodies.write(device, queue, &scene.bodies);

        let [width, height] = scene.size.map(|v| v as f32);
        let image_scale = scene.picture.as_ref().map_or([1.0; 2], |p| {
            let image = p.sharp.width() as f32 / p.sharp.height() as f32;
            let canvas = width / height;
            if canvas > image { [1.0, image / canvas] } else { [canvas / image, 1.0] }
        });
        let globals = Globals {
            size: [width, height],
            corner: scene.corner,
            to_linear: if self.to_linear { 1.0 } else { 0.0 },
            dim: scene.dim,
            blur: scene.blur,
            image_scale,
        };
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));

        let canvas = self.canvas.as_ref().expect("created above");
        let base = wgpu::Color { r: 0.027, g: 0.027, b: 0.035, a: 1.0 };
        let mut pass = begin(encoder, "scene", &canvas.color, wgpu::LoadOp::Clear(base));
        pass.set_bind_group(0, &self.globals_group, &[]);
        if let Some((_, group)) = &self.picture {
            pass.set_pipeline(&self.background_pipeline);
            pass.set_bind_group(1, group, &[]);
            pass.draw(0..4, 0..1);
        }
        for step in &scene.steps {
            match step {
                Step::Shapes(range) => {
                    pass.set_pipeline(&self.shape_pipeline);
                    pass.set_bind_group(1, &self.digits_group, &[]);
                    pass.set_vertex_buffer(0, self.shapes.buffer.slice(..));
                    pass.draw(0..4, range.clone());
                }
                Step::Body(body, segments) => {
                    drop(pass);
                    let far = wgpu::Color { r: 60000.0, g: 0.0, b: 0.0, a: 0.0 };
                    let mut distance = begin(encoder, "slider", &canvas.distance, wgpu::LoadOp::Clear(far));
                    distance.set_pipeline(&self.segment_pipeline);
                    distance.set_bind_group(0, &self.globals_group, &[]);
                    distance.set_vertex_buffer(0, self.segments.buffer.slice(..));
                    distance.draw(0..4, segments.clone());
                    drop(distance);

                    pass = begin(encoder, "scene", &canvas.color, wgpu::LoadOp::Load);
                    pass.set_pipeline(&self.body_pipeline);
                    pass.set_bind_group(0, &self.globals_group, &[]);
                    pass.set_bind_group(1, &canvas.distance_group, &[]);
                    pass.set_vertex_buffer(0, self.bodies.buffer.slice(..));
                    pass.draw(0..4, *body..*body + 1);
                }
            }
        }
    }

    fn copy_to(&self, pass: &mut wgpu::RenderPass<'static>) {
        let Some(canvas) = &self.canvas else { return };
        pass.set_pipeline(&self.copy_pipeline);
        pass.set_bind_group(0, &self.globals_group, &[]);
        pass.set_bind_group(1, &canvas.copy_group, &[]);
        pass.draw(0..4, 0..1);
    }

    fn new_canvas(&self, device: &wgpu::Device, size: [u32; 2]) -> Canvas {
        let texture = |label, format| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent(size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        };
        let color = texture("canvas", COLOR);
        let distance = texture("slider distance", DISTANCE);
        Canvas {
            size,
            copy_group: image_group(device, &self.image_layout, &self.sampler, &color, &color),
            distance_group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("slider distance"),
                layout: &self.distance_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&distance),
                }],
            }),
            color,
            distance,
        }
    }

    fn upload_picture(&self, device: &wgpu::Device, queue: &wgpu::Queue, picture: &Picture) -> wgpu::BindGroup {
        let upload = |image: &image::RgbaImage| {
            let size = [image.width(), image.height()];
            let texture = new_texture(device, "background", size, 1, COLOR);
            write_level(queue, &texture, 0, size, 4, image.as_raw());
            texture.create_view(&Default::default())
        };
        image_group(device, &self.image_layout, &self.sampler, &upload(&picture.sharp), &upload(&picture.blurred))
    }
}

fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}

fn image_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    first: &wgpu::TextureView,
    second: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("image"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(first) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(second) },
        ],
    })
}

fn new_texture(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
    levels: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(size),
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn write_level(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    level: u32,
    size: [u32; 2],
    bytes_per_pixel: u32,
    data: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: level,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * bytes_per_pixel),
            rows_per_image: Some(size[1]),
        },
        extent(size),
    );
}

fn upload_digits(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let atlas = digits::atlas();
    let format = wgpu::TextureFormat::R8Unorm;
    let texture = new_texture(device, "digits", atlas.size, atlas.levels.len() as u32, format);
    for (level, data) in atlas.levels.iter().enumerate() {
        write_level(queue, &texture, level as u32, atlas.size.map(|v| v >> level), 1, data);
    }
    texture.create_view(&Default::default())
}
