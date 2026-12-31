use crate::app::rendering::Renderer;
use anyhow::{Context, Result, bail, ensure};
use bevy::render::render_resource::TextureViewId;
use bevy::render::renderer::{RenderAdapter, RenderDevice, RenderInstance, RenderQueue};
use companion_wayland_gpu::{LayerGpuSurface, XdgGpuSurface};
use smithay_client_toolkit::shell::{wlr_layer::LayerSurface, xdg::window::Window};
use wayland_client::Connection;

enum NativeSurface {
    Layer(LayerGpuSurface),
    Xdg(XdgGpuSurface),
}

impl NativeSurface {
    fn surface(&self) -> &wgpu::Surface<'static> {
        match self {
            Self::Layer(native) => native.surface(),
            Self::Xdg(native) => native.surface(),
        }
    }
}

/// Owns GPU presentation resources tied to one native Wayland surface.
pub struct Presenter {
    native: NativeSurface,
    config: wgpu::SurfaceConfiguration,
    device: RenderDevice,
    queue: RenderQueue,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    binding: Option<(TextureViewId, wgpu::BindGroup)>,
    rectangle: wgpu::Buffer,
    occlusion: wgpu::Buffer,
    occlusion_capacity: usize,
    occlusion_limit: usize,
}

impl Presenter {
    /// Connects the shared renderer target to a premultiplied-alpha Wayland surface.
    ///
    /// # Errors
    /// Reports unsupported surface formats, alpha modes or GPU setup failure.
    pub fn new(renderer: &Renderer, connection: Connection, layer: LayerSurface) -> Result<Self> {
        Self::from_app(&renderer.app, connection, layer)
    }

    pub fn from_app(
        app: &bevy::prelude::App,
        connection: Connection,
        layer: LayerSurface,
    ) -> Result<Self> {
        let instance = app
            .sub_app(bevy::render::RenderApp)
            .world()
            .resource::<RenderInstance>();
        let native = NativeSurface::Layer(LayerGpuSurface::new(instance, connection, layer)?);
        Self::from_native(app, native)
    }

    pub fn from_app_xdg(
        app: &bevy::prelude::App,
        connection: Connection,
        window: Window,
    ) -> Result<Self> {
        let instance = app
            .sub_app(bevy::render::RenderApp)
            .world()
            .resource::<RenderInstance>();
        let native = NativeSurface::Xdg(XdgGpuSurface::new(instance, connection, window)?);
        Self::from_native(app, native)
    }

    fn from_native(app: &bevy::prelude::App, native: NativeSurface) -> Result<Self> {
        let world = app.sub_app(bevy::render::RenderApp).world();
        let adapter = world.resource::<RenderAdapter>();
        let device = world.resource::<RenderDevice>().clone();
        let queue = world.resource::<RenderQueue>().clone();
        let caps = native.surface().get_capabilities(adapter);
        ensure!(
            caps.alpha_modes
                .contains(&wgpu::CompositeAlphaMode::PreMultiplied),
            "GPU surface does not support premultiplied alpha"
        );
        let format = [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Rgba8Unorm,
        ]
        .into_iter()
        .find(|f| caps.formats.contains(f))
        .context("GPU surface has no supported linear-format alpha target")?;
        let present_mode =
            match std::env::var("DESKTOP_COMPANION_EXPERIMENT_PRESENT_MODE").as_deref() {
                Ok("mailbox") => wgpu::PresentMode::Mailbox,
                Ok("immediate") => wgpu::PresentMode::Immediate,
                Ok("fifo-relaxed") => wgpu::PresentMode::FifoRelaxed,
                Ok("fifo") => wgpu::PresentMode::Fifo,
                Err(_) if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) => {
                    wgpu::PresentMode::Mailbox
                }
                Err(_) => wgpu::PresentMode::Fifo,
                Ok(mode) => bail!("unknown experimental presentation mode {mode}"),
            };
        ensure!(
            caps.present_modes.contains(&present_mode),
            "presentation mode {present_mode:?} unavailable, supported modes: {:?}",
            caps.present_modes
        );
        let frame_latency =
            match std::env::var("DESKTOP_COMPANION_EXPERIMENT_FRAME_LATENCY").as_deref() {
                Ok("1") | Err(_) => 1,
                Ok("2") => 2,
                Ok(value) => bail!("unknown experimental frame latency {value}"),
            };
        if std::env::var_os("DESKTOP_COMPANION_TRACE_WINDOW_FOLLOW").is_some() {
            eprintln!(
                "Window follow surface: modes={:?} mode={present_mode:?} requested_latency={frame_latency}",
                caps.present_modes
            );
        }
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: 480,
            height: 560,
            present_mode,
            desired_maximum_frame_latency: frame_latency,
            alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
            view_formats: vec![],
        };
        let gpu = device.wgpu_device();
        let max_occlusion_bytes = device.limits().max_storage_buffer_binding_size as usize;
        let occlusion_limit = max_occlusion_bytes.saturating_sub(16) / 16;
        let occlusion_capacity = 64.min(occlusion_limit);
        let layout = gpu.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("avatar presentation layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = gpu.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("avatar presentation"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let shader = gpu.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("alpha-correct desktop presentation"),
            source: wgpu::ShaderSource::Wgsl(include_str!("present.wgsl").into()),
        });
        let pipeline = gpu.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("avatar GPU presentation"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = gpu.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let rectangle = gpu.create_buffer(&wgpu::BufferDescriptor {
            label: Some("logical avatar rectangle"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let occlusion = gpu.create_buffer(&wgpu::BufferDescriptor {
            label: Some("window pane occlusion"),
            size: (16 + occlusion_capacity * 16) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            native,
            config,
            device,
            queue,
            pipeline,
            layout,
            sampler,
            binding: None,
            rectangle,
            occlusion,
            occlusion_capacity,
            occlusion_limit,
        })
    }

    /// Returns whether the surface uses non-blocking latest-frame-wins presentation.
    pub fn is_mailbox(&self) -> bool {
        matches!(
            self.config.present_mode,
            wgpu::PresentMode::Mailbox | wgpu::PresentMode::Immediate
        )
    }

    /// Applies compositor-selected physical dimensions to the surface.
    ///
    /// # Errors
    /// Rejects unusable dimensions or unsupported GPU surface configuration.
    pub fn configure(&mut self, width: u32, height: u32) -> Result<()> {
        ensure!(
            width > 0 && height > 0 && width <= 8192 && height <= 8192,
            "invalid GPU surface size {width}x{height}"
        );
        self.config.width = width;
        self.config.height = height;
        self.native
            .surface()
            .configure(self.device.wgpu_device(), &self.config);
        Ok(())
    }

    /// Presents the current avatar target on the native layer surface.
    ///
    /// # Errors
    /// Reports surface acquisition, configuration or presentation failure.
    pub fn draw(
        &mut self,
        renderer: &Renderer,
        viewport: [f32; 4],
        visible: bool,
        occlusion_rects: &[[f32; 4]],
        foreground_fraction: f32,
        before_present: impl FnOnce(),
    ) -> Result<bool> {
        self.draw_view(
            renderer.source_view(),
            viewport,
            visible,
            occlusion_rects,
            foreground_fraction,
            before_present,
        )
    }

    pub fn draw_view(
        &mut self,
        source_view: Option<bevy::render::render_resource::TextureView>,
        viewport: [f32; 4],
        visible: bool,
        occlusion_rects: &[[f32; 4]],
        foreground_fraction: f32,
        before_present: impl FnOnce(),
    ) -> Result<bool> {
        self.draw_view_region(
            source_view,
            viewport,
            [0.0, 0.0, 1.0, 1.0],
            visible,
            occlusion_rects,
            foreground_fraction,
            before_present,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_view_region(
        &mut self,
        source_view: Option<bevy::render::render_resource::TextureView>,
        viewport: [f32; 4],
        source: [f32; 4],
        visible: bool,
        occlusion_rects: &[[f32; 4]],
        foreground_fraction: f32,
        before_present: impl FnOnce(),
    ) -> Result<bool> {
        self.draw_view_region_timed(
            source_view,
            viewport,
            source,
            visible,
            occlusion_rects,
            foreground_fraction,
            before_present,
        )
        .map(|(drawn, _)| drawn)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_view_region_timed(
        &mut self,
        source_view: Option<bevy::render::render_resource::TextureView>,
        viewport: [f32; 4],
        source: [f32; 4],
        visible: bool,
        occlusion_rects: &[[f32; 4]],
        foreground_fraction: f32,
        before_present: impl FnOnce(),
    ) -> Result<(bool, std::time::Duration)> {
        let started = std::time::Instant::now();
        let frame = self.acquire_frame()?;
        let acquired = started.elapsed();
        self.draw_view_region_acquired(
            source_view,
            viewport,
            source,
            visible,
            occlusion_rects,
            foreground_fraction,
            frame,
            before_present,
        )
        .map(|drawn| (drawn, acquired))
    }

    pub fn acquire_frame(&self) -> Result<Option<wgpu::SurfaceTexture>> {
        Ok(match self.native.surface().get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Some(frame),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => None,
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.native
                    .surface()
                    .configure(self.device.wgpu_device(), &self.config);
                None
            }
            other => bail!("acquiring desktop GPU frame: {other:?}"),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_view_region_acquired(
        &mut self,
        source_view: Option<bevy::render::render_resource::TextureView>,
        viewport: [f32; 4],
        source: [f32; 4],
        visible: bool,
        occlusion_rects: &[[f32; 4]],
        foreground_fraction: f32,
        frame: Option<wgpu::SurfaceTexture>,
        before_present: impl FnOnce(),
    ) -> Result<bool> {
        // Clip in the full surface rather than using an invalid negative GPU viewport.
        let rect = [
            viewport[0] / self.config.width as f32,
            viewport[1] / self.config.height as f32,
            viewport[2] / self.config.width as f32,
            viewport[3] / self.config.height as f32,
        ];
        let bytes: Vec<u8> = rect
            .into_iter()
            .chain(source)
            .flat_map(f32::to_ne_bytes)
            .collect();
        self.queue.write_buffer(&self.rectangle, 0, &bytes);
        ensure!(
            occlusion_rects.len() <= self.occlusion_limit,
            "window occlusion needs {} rectangles but the GPU storage binding supports {}",
            occlusion_rects.len(),
            self.occlusion_limit,
        );
        if occlusion_rects.len() > self.occlusion_capacity {
            self.occlusion_capacity = occlusion_rects
                .len()
                .next_power_of_two()
                .min(self.occlusion_limit);
            self.occlusion = self
                .device
                .wgpu_device()
                .create_buffer(&wgpu::BufferDescriptor {
                    label: Some("window pane occlusion"),
                    size: (16 + self.occlusion_capacity * 16) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            self.binding = None;
        }
        let mut mask = Vec::with_capacity(16 + occlusion_rects.len() * 16);
        mask.extend_from_slice(&(occlusion_rects.len() as u32).to_ne_bytes());
        mask.extend_from_slice(&foreground_fraction.clamp(0.0, 1.0).to_ne_bytes());
        mask.extend_from_slice(&(self.config.width as f32).to_ne_bytes());
        mask.extend_from_slice(&(self.config.height as f32).to_ne_bytes());
        for rect in occlusion_rects {
            for value in rect {
                mask.extend_from_slice(&value.to_ne_bytes());
            }
        }
        self.queue.write_buffer(&self.occlusion, 0, &mask);
        let Some(view) = source_view else {
            return Ok(false);
        };
        if self.binding.as_ref().is_none_or(|(id, _)| *id != view.id()) {
            let binding = self
                .device
                .wgpu_device()
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("avatar image on GPU"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: self.rectangle.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: self.occlusion.as_entire_binding(),
                        },
                    ],
                });
            self.binding = Some((view.id(), binding));
        }
        let Some(frame) = frame else {
            return Ok(false);
        };
        let target = frame.texture.create_view(&Default::default());
        let mut encoder = self
            .device
            .wgpu_device()
            .create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("desktop alpha compositing"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_viewport(
                0.0,
                0.0,
                self.config.width as f32,
                self.config.height as f32,
                0.0,
                1.0,
            );
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, self.binding.as_ref().map(|(_, binding)| binding), &[]);
            if visible {
                pass.draw(0..3, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
        before_present();
        self.queue.present(frame);
        Ok(true)
    }
}
