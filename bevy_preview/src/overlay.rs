use std::{collections::HashMap, mem, ops::Range};

use bevy::{
    camera::NormalizedRenderTarget,
    core_pipeline::{Core3d, upscaling::upscaling},
    prelude::*,
    render::{
        ExtractSchedule, GpuResourceAppExt, MainWorld, Render, RenderApp, RenderSystems,
        camera::ExtractedCamera,
        render_resource::{binding_types::*, *},
        renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery},
        view::ViewTarget,
    },
    window::{MonitorSelection, PrimaryWindow, WindowMode, WindowRef},
    winit::{RawWinitWindowEvent, WINIT_WINDOWS},
};
use egui::{
    TextureFilter, TextureId, TextureOptions, TextureWrapMode, ViewportCommand, ViewportId,
    epaint::{ImageDelta, Primitive, Vertex, ViewportInPixels},
};

pub(crate) struct OverlayPlugin;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct InputReady;

#[derive(Resource)]
pub(crate) struct Hud {
    pub ctx: egui::Context,
    pub show: bool,
    pub injected: Vec<egui::Event>,
}

impl Default for Hud {
    fn default() -> Self {
        let ctx = egui::Context::default();
        // A discard request cannot replay the game's Update schedule.
        ctx.options_mut(|options| options.max_passes = std::num::NonZeroUsize::MIN);
        Self {
            ctx,
            show: true,
            injected: Vec::new(),
        }
    }
}

// NonSend keeps both accesses to WINIT_WINDOWS on the event loop thread.
#[derive(Default)]
struct NativeInput(Option<egui_winit::State>);

impl Plugin for OverlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Hud>()
            .init_resource::<PaintFrame>()
            .init_non_send::<NativeInput>()
            .add_systems(PreUpdate, begin_pass.in_set(InputReady))
            .add_systems(PostUpdate, end_pass);

        app.sub_app_mut(RenderApp)
            .init_resource::<PaintFrame>()
            .init_gpu_resource::<Painter>()
            .add_systems(ExtractSchedule, extract_frame.ambiguous_with_all())
            .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources))
            .add_systems(Core3d, paint.after(upscaling))
            .add_systems(Render, free_textures.in_set(RenderSystems::Cleanup));
    }
}

fn begin_pass(
    mut hud: ResMut<Hud>,
    mut native: NonSendMut<NativeInput>,
    primary: Query<Entity, With<PrimaryWindow>>,
    mut events: MessageReader<RawWinitWindowEvent>,
    device: Res<RenderDevice>,
    scripted: Option<Res<crate::acceptance::Probe>>,
) {
    let mut raw = WINIT_WINDOWS
        .with_borrow(|windows| {
            let window = windows.get_window(primary.single().ok()?)?;
            let init = native.0.is_none();
            let state = native.0.get_or_insert_with(|| {
                egui_winit::State::new(
                    hud.ctx.clone(),
                    ViewportId::ROOT,
                    &**window,
                    Some(window.scale_factor() as f32),
                    window.theme(),
                    Some(device.limits().max_texture_dimension_2d as usize),
                )
            });
            for event in events.read() {
                if event.window_id == window.id() {
                    let _ = state.on_window_event(window, &event.event);
                }
            }
            let mut input = state.take_egui_input(window);
            let info = input.viewports.entry(ViewportId::ROOT).or_default();
            egui_winit::update_viewport_info(info, &hud.ctx, window, init);
            input.focused = info.focused.unwrap_or(input.focused);
            Some(input)
        })
        .unwrap_or_default();
    if scripted.is_some() {
        raw.events.clear();
        raw.modifiers = egui::Modifiers::NONE;
        raw.focused = true;
    }
    raw.events.append(&mut hud.injected);
    hud.ctx.begin_pass(raw);
}

fn end_pass(
    hud: Res<Hud>,
    mut native: NonSendMut<NativeInput>,
    mut primary: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
    mut frame: ResMut<PaintFrame>,
) {
    let output = hud.ctx.end_pass();
    if let Some(root) = output.viewport_output.get(&ViewportId::ROOT) {
        for command in &root.commands {
            match command {
                ViewportCommand::Close => {
                    exit.write(AppExit::Success);
                }
                ViewportCommand::Fullscreen(fullscreen) => {
                    if let Ok((_, mut window)) = primary.single_mut() {
                        window.mode = if *fullscreen {
                            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
                        } else {
                            WindowMode::Windowed
                        };
                    }
                }
                _ => {}
            }
        }
    }
    let entity = primary.single().ok().map(|(entity, _)| entity);
    WINIT_WINDOWS.with_borrow(|windows| {
        if let Some(window) = entity.and_then(|id| windows.get_window(id))
            && let Some(state) = &mut native.0
        {
            state.handle_platform_output(window, output.platform_output);
        }
    });
    frame.target = WindowRef::Primary
        .normalize(entity)
        .map(NormalizedRenderTarget::Window);
    frame.update(
        &hud,
        output.pixels_per_point,
        output.shapes,
        output.textures_delta,
    );
}

#[derive(Resource, Default)]
struct PaintFrame {
    target: Option<NormalizedRenderTarget>,
    pixels_per_point: f32,
    primitives: Vec<egui::ClippedPrimitive>,
    textures: egui::TexturesDelta,
}

impl PaintFrame {
    fn update(
        &mut self,
        hud: &Hud,
        pixels_per_point: f32,
        shapes: Vec<egui::epaint::ClippedShape>,
        textures: egui::TexturesDelta,
    ) {
        self.pixels_per_point = pixels_per_point;
        self.primitives = if hud.show {
            hud.ctx.tessellate(shapes, pixels_per_point)
        } else {
            Vec::new()
        };
        // Hidden frames can contain the only full upload of the font atlas.
        if self.textures.is_empty() {
            self.textures = textures;
        } else {
            self.textures.append(textures);
        }
    }

    fn meshes(&self) -> impl Iterator<Item = (&egui::Rect, &egui::Mesh)> {
        self.primitives
            .iter()
            .filter_map(|item| match &item.primitive {
                Primitive::Mesh(mesh) if !mesh.indices.is_empty() => Some((&item.clip_rect, mesh)),
                _ => None,
            })
    }

    fn draws(&self, size: [u32; 2]) -> impl Iterator<Item = Draw> {
        let mut first = 0;
        let mut base = 0;
        self.meshes().filter_map(move |(rect, mesh)| {
            let clip = ViewportInPixels::from_points(rect, self.pixels_per_point, size);
            let end = first + mesh.indices.len() as u32;
            let draw = Draw {
                texture: mesh.texture_id,
                clip,
                indices: first..end,
                base_vertex: base,
            };
            // Even a fully clipped draw occupies space in the packed buffers.
            first = end;
            base += mesh.vertices.len() as i32;
            (draw.clip.width_px > 0 && draw.clip.height_px > 0).then_some(draw)
        })
    }
}

struct Draw {
    texture: TextureId,
    clip: ViewportInPixels,
    indices: Range<u32>,
    base_vertex: i32,
}

fn extract_frame(mut main: ResMut<MainWorld>, mut frame: ResMut<PaintFrame>) {
    *frame = mem::take(&mut *main.resource_mut::<PaintFrame>());
}

#[derive(Resource)]
struct Painter {
    layout: BindGroupLayout,
    transform: Buffer,
    last_scale: [f32; 2],
    pipeline: Option<(TextureFormat, RenderPipeline)>,
    textures: HashMap<TextureId, UiTexture>,
    geometry: Option<Buffer>,
    index_offset: u64,
}

impl FromWorld for Painter {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>();
        let layout = device.create_bind_group_layout(
            "egui layout",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    uniform_buffer::<Vec4>(false).visibility(ShaderStages::VERTEX),
                    texture_2d(TextureSampleType::Float { filterable: true }),
                    sampler(SamplerBindingType::Filtering),
                ),
            ),
        );
        let transform = device.create_buffer(&BufferDescriptor {
            label: Some("egui transform"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            layout,
            transform,
            last_scale: [0.0; 2],
            pipeline: None,
            textures: default(),
            geometry: None,
            index_offset: 0,
        }
    }
}

impl Painter {
    fn make_pipeline(&self, device: &RenderDevice, format: TextureFormat) -> RenderPipeline {
        let shader = device.create_and_validate_shader_module(ShaderModuleDescriptor {
            label: Some("egui"),
            source: ShaderSource::Wgsl(include_str!("overlay.wgsl").into()),
        });
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("egui"),
            bind_group_layouts: &[Some(&self.layout)],
            immediate_size: 0,
        });
        device.create_render_pipeline(&RawRenderPipelineDescriptor {
            label: Some("egui"),
            layout: Some(&layout),
            vertex: RawVertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: default(),
                buffers: &[Some(RawVertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &[
                        VertexAttribute {
                            format: VertexFormat::Float32x2,
                            offset: mem::offset_of!(Vertex, pos) as u64,
                            shader_location: 0,
                        },
                        VertexAttribute {
                            format: VertexFormat::Float32x2,
                            offset: mem::offset_of!(Vertex, uv) as u64,
                            shader_location: 1,
                        },
                        VertexAttribute {
                            format: VertexFormat::Unorm8x4,
                            offset: mem::offset_of!(Vertex, color) as u64,
                            shader_location: 2,
                        },
                    ],
                })],
            },
            fragment: Some(RawFragmentState {
                module: &shader,
                entry_point: Some(if format.is_srgb() { "linear" } else { "gamma" }),
                compilation_options: default(),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: default(),
            depth_stencil: None,
            multisample: default(),
            multiview_mask: None,
            cache: None,
        })
    }

    fn bind(&self, device: &RenderDevice, texture: &Texture, options: TextureOptions) -> BindGroup {
        let filter = |mode| match mode {
            TextureFilter::Nearest => FilterMode::Nearest,
            TextureFilter::Linear => FilterMode::Linear,
        };
        let wrap = match options.wrap_mode {
            TextureWrapMode::ClampToEdge => AddressMode::ClampToEdge,
            TextureWrapMode::Repeat => AddressMode::Repeat,
            TextureWrapMode::MirroredRepeat => AddressMode::MirrorRepeat,
        };
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: filter(options.magnification),
            min_filter: filter(options.minification),
            address_mode_u: wrap,
            address_mode_v: wrap,
            ..default()
        });
        let view = texture.create_view(&default());
        device.create_bind_group(
            "egui texture",
            &self.layout,
            &BindGroupEntries::sequential((self.transform.as_entire_binding(), &view, &sampler)),
        )
    }

    fn upload_texture(
        &mut self,
        device: &RenderDevice,
        queue: &RenderQueue,
        id: TextureId,
        delta: &ImageDelta,
    ) {
        let [width, height] = delta.image.size();
        let size = Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        };
        if delta.pos.is_none() {
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("egui texture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let bind_group = self.bind(device, &texture, delta.options);
            self.textures.insert(
                id,
                UiTexture {
                    texture,
                    bind_group,
                    options: delta.options,
                },
            );
        }
        let Some(image) = self.textures.get(&id) else {
            warn!("egui texture patch before initial allocation: {id:?}");
            return;
        };
        let [x, y] = delta.pos.unwrap_or_default();
        let font_pixels;
        let pixels = match &delta.image {
            egui::ImageData::Color(image) => &image.pixels,
            egui::ImageData::Font(font) => {
                font_pixels = font.srgba_pixels(None).collect::<Vec<_>>();
                &font_pixels
            }
        };
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &image.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: x as u32,
                    y: y as u32,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            bytemuck::cast_slice(pixels),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.width),
                rows_per_image: None,
            },
            size,
        );
        if image.options != delta.options {
            let group = self.bind(device, &image.texture, delta.options);
            let image = self.textures.get_mut(&id).unwrap();
            image.bind_group = group;
            image.options = delta.options;
        }
    }
}

struct UiTexture {
    texture: Texture,
    bind_group: BindGroup,
    options: TextureOptions,
}

fn prepare(
    frame: Res<PaintFrame>,
    mut painter: ResMut<Painter>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    for (id, delta) in &frame.textures.set {
        painter.upload_texture(&device, &queue, *id, delta);
    }

    // One staging allocation; preserve egui's mesh-local indices via base_vertex.
    let (vertices, indices) = frame.meshes().fold((0, 0), |(v, i), (_, mesh)| {
        (v + mesh.vertices.len(), i + mesh.indices.len())
    });
    painter.index_offset = (vertices * size_of::<Vertex>()) as u64;
    if indices == 0 {
        return;
    }
    let size = painter.index_offset + (indices * size_of::<u32>()) as u64;
    if painter
        .geometry
        .as_ref()
        .is_none_or(|buffer| buffer.size() < size)
    {
        painter.geometry = Some(device.create_buffer(&BufferDescriptor {
            label: Some("egui meshes"),
            size: size.next_power_of_two(),
            usage: BufferUsages::COPY_DST | BufferUsages::VERTEX | BufferUsages::INDEX,
            mapped_at_creation: false,
        }));
    }
    let mut staging = queue
        .write_buffer_with(
            painter.geometry.as_ref().unwrap(),
            0,
            BufferSize::new(size).unwrap(),
        )
        .expect("egui mesh upload");
    let mut v = 0;
    let mut i = painter.index_offset as usize;
    for (_, mesh) in frame.meshes() {
        let vertices = bytemuck::cast_slice::<_, u8>(&mesh.vertices);
        let indices = bytemuck::cast_slice::<_, u8>(&mesh.indices);
        staging
            .slice(v..v + vertices.len())
            .copy_from_slice(vertices);
        staging.slice(i..i + indices.len()).copy_from_slice(indices);
        v += vertices.len();
        i += indices.len();
    }
}

fn paint(
    view: ViewQuery<(&ViewTarget, &ExtractedCamera)>,
    frame: Res<PaintFrame>,
    mut painter: ResMut<Painter>,
    queue: Res<RenderQueue>,
    mut ctx: RenderContext,
) {
    let (target, camera) = view.into_inner();
    if painter.index_offset == 0 || camera.target != frame.target || frame.target.is_none() {
        return;
    }
    // Bevy substitutes the screenshot attachment here when capturing the window.
    let Some(attachment) = target.out_texture_color_attachment(None) else {
        return;
    };
    let format = target.out_texture_view_format().unwrap();
    if painter
        .pipeline
        .as_ref()
        .is_none_or(|(old, _)| *old != format)
    {
        painter.pipeline = Some((format, painter.make_pipeline(ctx.render_device(), format)));
    }
    let size = attachment.view.texture().size();
    let factor = 2.0 * frame.pixels_per_point;
    let scale = [factor / size.width as f32, -factor / size.height as f32];
    if painter.last_scale != scale {
        let transform = [scale[0], scale[1], -1.0, 1.0];
        queue.write_buffer(&painter.transform, 0, bytemuck::bytes_of(&transform));
        painter.last_scale = scale;
    }
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&RenderPassDescriptor {
            label: Some("egui overlay"),
            color_attachments: &[Some(attachment)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    let buffer = painter.geometry.as_ref().unwrap();
    pass.set_pipeline(&painter.pipeline.as_ref().unwrap().1);
    pass.set_vertex_buffer(0, *buffer.slice(..painter.index_offset));
    pass.set_index_buffer(*buffer.slice(painter.index_offset..), IndexFormat::Uint32);
    for draw in frame.draws([size.width, size.height]) {
        let Some(image) = painter.textures.get(&draw.texture) else {
            continue;
        };
        let clip = draw.clip;
        pass.set_scissor_rect(
            clip.left_px as u32,
            clip.top_px as u32,
            clip.width_px as u32,
            clip.height_px as u32,
        );
        pass.set_bind_group(0, &image.bind_group, &[]);
        pass.draw_indexed(draw.indices, draw.base_vertex, 0..1);
    }
}

fn free_textures(mut frame: ResMut<PaintFrame>, mut painter: ResMut<Painter>) {
    for id in &frame.textures.free {
        painter.textures.remove(id);
    }
    // Drop this frame's CPU meshes here, not during the next synchronized extraction.
    *frame = default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_mesh_does_not_shift_next_mesh_or_invert_dpi_scissor() {
        let quad = |clip_rect| {
            let mut mesh = egui::Mesh::default();
            mesh.add_colored_rect(clip_rect, egui::Color32::WHITE);
            egui::ClippedPrimitive {
                clip_rect,
                primitive: Primitive::Mesh(mesh),
            }
        };
        let frame = PaintFrame {
            pixels_per_point: 1.5,
            primitives: vec![
                quad(egui::Rect::from_min_max(
                    egui::pos2(-10., -10.),
                    egui::pos2(-1., -1.),
                )),
                quad(egui::Rect::from_min_max(
                    egui::pos2(-1., 3.),
                    egui::pos2(8., 12.),
                )),
            ],
            ..default()
        };
        let mut draws = frame.draws([10, 16]);
        let draw = draws.next().unwrap();
        assert_eq!(draw.indices, 6..12);
        assert_eq!(draw.base_vertex, 4);
        let c = draw.clip;
        assert_eq!(
            [c.left_px, c.top_px, c.width_px, c.height_px],
            [0, 5, 10, 11]
        );
        assert!(draws.next().is_none());
    }

    #[test]
    fn hidden_ui_still_uploads_textures_needed_when_shown() {
        let mut hud = Hud {
            show: false,
            ..default()
        };
        let mut frame = PaintFrame::default();
        let texture = hud.ctx.load_texture(
            "swatch",
            egui::ColorImage::new([2, 2], egui::Color32::RED),
            TextureOptions::LINEAR,
        );
        for show in [false, true] {
            hud.show = show;
            hud.ctx.begin_pass(default());
            hud.ctx.debug_painter().image(
                texture.id(),
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(10., 10.)),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
            let output = hud.ctx.end_pass();
            frame.update(
                &hud,
                output.pixels_per_point,
                output.shapes,
                output.textures_delta,
            );
            assert_eq!(
                frame.meshes().any(|(_, m)| m.texture_id == texture.id()),
                show
            );
            let uploads = mem::take(&mut frame.textures);
            assert_eq!(uploads.set.iter().any(|(id, _)| *id == texture.id()), !show);
        }
    }
}
