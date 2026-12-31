//! On-demand raster tiles for Qt's QWidget backing store. The optical passes are
//! liquid-rust's own. No desktop data is accepted by this process.
use liquid_rust::{Color, Frame, Glass, Material, Rect, Renderer, Scene, Shape, Vec2};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const SIZE: wgpu::Extent3d = wgpu::Extent3d {
    width: 1024,
    height: 192,
    depth_or_array_layers: 1,
};
const PAD: u32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Track {
    vertical: bool,
    inverted: bool,
    thickness: u32,
    unfilled: [u8; 3],
    filled: [u8; 3],
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Underlay {
    plate: [u8; 3],
    track: Option<Track>,
}

impl Underlay {
    fn pixel(self, x: u32, y: u32) -> [u8; 3] {
        let Some(track) = self.track else {
            return self.plate;
        };
        let (cross, along, cross_extent, along_extent) = if track.vertical {
            (x, y, track.width, track.height)
        } else {
            (y, x, track.height, track.width)
        };
        let across = 2 * (cross as i32 - PAD as i32) + 1 - cross_extent as i32;
        if across.unsigned_abs() * 100 >= track.thickness {
            return self.plate;
        }
        let start = 2 * (along as i32 - PAD as i32) + 1 < along_extent as i32;
        if start != track.inverted {
            track.filled
        } else {
            track.unfilled
        }
    }
}

#[derive(Debug)]
struct Request {
    width: u32,
    height: u32,
    dpr: f32,
    radius: f32,
    underlay: Underlay,
    tint: u32,
    kind: u32,
    dark: bool,
    pressed: bool,
    gloss: f32,
    edge_gloss: f32,
    light_angle: f32,
    highlight_spread: f32,
    edge_shade: f32,
}

impl Request {
    fn read(reader: &mut impl Read) -> io::Result<Option<Self>> {
        let mut data = [0; 72];
        if reader.read(&mut data[..1])? == 0 {
            return Ok(None);
        }
        reader.read_exact(&mut data[1..])?;
        let word = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
        let rgb = |i: usize| [data[i * 4 + 2], data[i * 4 + 1], data[i * 4]];
        let req = Self {
            width: word(1),
            height: word(2),
            dpr: word(3) as f32 / 100.0,
            radius: word(4) as f32 / 100.0,
            underlay: Underlay {
                plate: rgb(5),
                track: (word(11) != 0).then(|| Track {
                    vertical: word(10) & 1 != 0,
                    inverted: word(10) & 2 != 0,
                    thickness: word(11),
                    unfilled: rgb(12),
                    filled: rgb(13),
                    width: word(1),
                    height: word(2),
                }),
            },
            tint: word(6),
            kind: word(7),
            dark: word(8) & 1 != 0,
            pressed: word(8) & 2 != 0,
            gloss: word(9) as f32 / 100.0,
            edge_gloss: word(14) as f32 / 100.0,
            light_angle: word(15) as f32,
            highlight_spread: word(16) as f32 / 100.0,
            edge_shade: word(17) as f32 / 100.0,
        };
        if word(0) != 0x34474344
            || !(3..=SIZE.width - 2 * PAD).contains(&req.width)
            || !(3..=SIZE.height - 2 * PAD).contains(&req.height)
            || !(0.75..=4.0).contains(&req.dpr)
            || req.radius > 100.0
            || req.kind > 2
            || req.gloss > 1.0
            || req.edge_gloss > 1.0
            || req.light_angle >= 360.0
            || req.highlight_spread > 1.0
            || req.edge_shade > 1.0
            || word(10) > 3
            || word(11) > 2800
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid optical tile",
            ));
        }
        Ok(Some(req))
    }

    fn scene(&self) -> Scene {
        let mut material = match self.kind {
            1 => Material::clear(),
            2 => Material::tinted(Color::hex(self.tint).with_alpha(0.46)),
            _ => Material::regular(),
        };
        material.depth = material.depth.min(self.height as f32 / self.dpr * 0.40);
        material.adaptive = false;
        material.specular = (material.specular * self.gloss * 1.35).min(1.0);
        material.rim *= self.edge_gloss;
        material.rim_shade *= self.edge_shade;
        material.splay = self.highlight_spread;
        material.shadow.opacity = 0.0;
        material.edge = 0.0;

        let mut scene = Scene::new();
        scene.appearance.dark = self.dark;
        scene.set_light_angle(self.light_angle);
        let rect = Rect::new(
            PAD as f32 / self.dpr,
            PAD as f32 / self.dpr,
            self.width as f32 / self.dpr,
            self.height as f32 / self.dpr,
        );
        let shape = Shape::Rounded(self.radius);
        scene.add(Glass::new(rect).shape(shape).material(material));
        while scene.update(1.0 / 120.0) {}
        if self.pressed {
            scene.pointer_down(Vec2::new(
                (PAD as f32 + self.width as f32 * 0.48) / self.dpr,
                (PAD as f32 + self.height as f32 * 0.37) / self.dpr,
            ));
            for _ in 0..10 {
                scene.update(1.0 / 120.0);
            }
        }
        scene
    }
}

fn trace(stage: &str) {
    if std::env::var_os("DC_OPTICAL_TRACE").is_none() {
        return;
    }
    if let Ok(memory) = std::fs::read_to_string("/proc/self/smaps_rollup") {
        let fields: Vec<_> = memory
            .lines()
            .filter(|line| {
                ["Rss:", "Pss:", "Private_Clean:", "Private_Dirty:"]
                    .iter()
                    .any(|key| line.starts_with(key))
            })
            .collect();
        eprintln!("optical stage={stage} {}", fields.join(" "));
    }
}

struct Worker {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    source: wgpu::Texture,
    target: wgpu::Texture,
    source_view: wgpu::TextureView,
    target_view: wgpu::TextureView,
    staging: wgpu::Buffer,
    current_background: Option<Underlay>,
}

fn backend_label(backend: wgpu::Backend) -> &'static str {
    match backend {
        wgpu::Backend::Vulkan => "vulkan",
        wgpu::Backend::Dx12 => "dx12",
        wgpu::Backend::Metal => "metal",
        wgpu::Backend::Gl => "gl",
        wgpu::Backend::BrowserWebGpu => "webgpu",
        wgpu::Backend::Noop => "noop",
    }
}

fn device_type_label(device_type: wgpu::DeviceType) -> &'static str {
    match device_type {
        wgpu::DeviceType::DiscreteGpu => "discreteGpu",
        wgpu::DeviceType::IntegratedGpu => "integratedGpu",
        wgpu::DeviceType::VirtualGpu => "virtualGpu",
        wgpu::DeviceType::Cpu => "cpu",
        wgpu::DeviceType::Other => "other",
    }
}

fn adapter_id_for(backend: &str, vendor: u32, device: u32, pci_bus_id: &str, ordinal: usize) -> String {
    let bus = if pci_bus_id.is_empty() { "none" } else { pci_bus_id };
    format!("{backend}:{vendor:04x}:{device:04x}:{bus}:{ordinal}")
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn opt_json_string(value: Option<&str>) -> String {
    value.map(json_escape).unwrap_or_else(|| "null".to_owned())
}

fn create_instance() -> (wgpu::Instance, wgpu::Backends) {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle().with_env();
    if cfg!(target_os = "linux") && std::env::var_os("WGPU_BACKEND").is_none() {
        desc.backends = wgpu::Backends::VULKAN;
    }
    let backends = desc.backends;
    (wgpu::Instance::new(desc), backends)
}

fn enumerate_identified_adapters(
    instance: &wgpu::Instance,
    backends: wgpu::Backends,
) -> Vec<(String, wgpu::AdapterInfo, wgpu::Adapter)> {
    let adapters = pollster::block_on(instance.enumerate_adapters(backends));
    let mut ordinals: BTreeMap<(String, u32, u32, String), usize> = BTreeMap::new();
    let mut result = Vec::with_capacity(adapters.len());
    for adapter in adapters {
        let info = adapter.get_info();
        let backend = backend_label(info.backend).to_owned();
        let key = (backend.clone(), info.vendor, info.device, info.device_pci_bus_id.clone());
        let ordinal = *ordinals.entry(key).and_modify(|n| *n += 1).or_insert(0);
        let id = adapter_id_for(&backend, info.vendor, info.device, &info.device_pci_bus_id, ordinal);
        result.push((id, info, adapter));
    }
    result
}

fn list_adapters_json() -> String {
    let (instance, backends) = create_instance();
    let adapters = enumerate_identified_adapters(&instance, backends);
    let mut out = String::from("[");
    for (idx, (id, info, _adapter)) in adapters.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let backend = backend_label(info.backend);
        let driver = if info.driver_info.is_empty() {
            info.driver.clone()
        } else if info.driver.is_empty() {
            info.driver_info.clone()
        } else {
            format!("{} ({})", info.driver, info.driver_info)
        };
        out.push_str(&format!(
            "{{\"id\":{},\"name\":{},\"vendor\":{},\"device\":{},\"pciBusId\":{},\"deviceType\":{},\"backend\":{},\"driver\":{}}}",
            json_escape(id),
            json_escape(&info.name),
            info.vendor,
            info.device,
            json_escape(&info.device_pci_bus_id),
            json_escape(device_type_label(info.device_type)),
            json_escape(backend),
            json_escape(&driver),
        ));
    }
    out.push(']');
    out
}

impl Worker {
    fn new(requested_adapter: Option<&str>) -> Result<Self, Box<dyn std::error::Error>> {
        trace("before-instance");
        let (instance, backends) = create_instance();
        trace("instance");
        let identified = enumerate_identified_adapters(&instance, backends);
        let requested = requested_adapter
            .map(str::trim)
            .filter(|id| !id.is_empty() && !id.eq_ignore_ascii_case("auto"));

        let mut fallback_reason: Option<String> = None;
        let mut chosen: Option<(String, wgpu::AdapterInfo, wgpu::Device, wgpu::Queue)> = None;

        if let Some(target_id) = requested {
            if let Some((id, info, adapter)) = identified.iter().find(|(id, _, _)| id == target_id) {
                match pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    ..Default::default()
                })) {
                    Ok((device, queue)) => {
                        chosen = Some((id.clone(), info.clone(), device, queue));
                    }
                    Err(err) => {
                        fallback_reason = Some(format!(
                            "Requested adapter '{}' failed device creation: {err}",
                            info.name
                        ));
                    }
                }
            } else {
                fallback_reason = Some(format!(
                    "Requested adapter '{target_id}' is not currently available"
                ));
            }
        }

        if chosen.is_none() {
            let options = wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::from_env()
                    .unwrap_or(wgpu::PowerPreference::LowPower),
                ..Default::default()
            };
            let adapter = pollster::block_on(instance.request_adapter(&options))?;
            let info = adapter.get_info();
            let active_id = identified
                .iter()
                .find(|(_, candidate, _)| {
                    candidate.backend == info.backend
                        && candidate.vendor == info.vendor
                        && candidate.device == info.device
                        && candidate.device_pci_bus_id == info.device_pci_bus_id
                })
                .map(|(id, _, _)| id.clone())
                .unwrap_or_else(|| {
                    adapter_id_for(
                        backend_label(info.backend),
                        info.vendor,
                        info.device,
                        &info.device_pci_bus_id,
                        0,
                    )
                });
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    ..Default::default()
                }))?;
            chosen = Some((active_id, info, device, queue));
        }

        let (active_id, info, device, queue) = chosen.expect("chosen optical adapter");
        if matches!(info.device_type, wgpu::DeviceType::Cpu)
            || matches!(info.backend, wgpu::Backend::Noop)
        {
            return Err("Liquid Glass requires a hardware graphics adapter".into());
        }
        trace("adapter");
        trace("device");
        let renderer = Renderer::new(&device, FORMAT);
        trace("pipelines");
        let driver = if info.driver_info.is_empty() {
            info.driver.clone()
        } else if info.driver.is_empty() {
            info.driver_info.clone()
        } else {
            format!("{} ({})", info.driver, info.driver_info)
        };
        eprintln!(
            "DC_OPTICAL_STATUS:{{\"requestedId\":{},\"activeId\":{},\"activeName\":{},\"activeBackend\":{},\"activeDriver\":{},\"fallbackReason\":{},\"verified\":true}}",
            opt_json_string(requested),
            json_escape(&active_id),
            json_escape(&info.name),
            json_escape(backend_label(info.backend)),
            json_escape(&driver),
            opt_json_string(fallback_reason.as_deref()),
        );
        eprintln!("optical device={} backend={:?}", info.name, info.backend);
        let texture = |label, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: SIZE,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let source = texture(
            "window coat",
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let target = texture(
            "optical tile",
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let source_view = source.create_view(&Default::default());
        let target_view = target.create_view(&Default::default());
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("optical tile readback"),
            size: u64::from(SIZE.width) * u64::from(SIZE.height) * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        trace("atlas");
        Ok(Self {
            device,
            queue,
            renderer,
            source,
            target,
            source_view,
            target_view,
            staging,
            current_background: None,
        })
    }

    fn render(
        &mut self,
        req: Request,
        writer: &mut impl Write,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let start = Instant::now();
        let changed = self.current_background != Some(req.underlay);
        if changed {
            // Keep the straight RGB of the app's tint available to the shader.
            // The alpha channel is zero so the render records the glass coverage.
            let mut input = Vec::with_capacity((SIZE.width * SIZE.height * 4) as usize);
            if req.underlay.track.is_some() {
                for y in 0..SIZE.height {
                    for x in 0..SIZE.width {
                        let [r, g, b] = req.underlay.pixel(x, y);
                        input.extend_from_slice(&[r, g, b, 0]);
                    }
                }
            } else {
                let [r, g, b] = req.underlay.plate;
                input = [r, g, b, 0].repeat((SIZE.width * SIZE.height) as usize);
            }
            self.queue.write_texture(
                self.source.as_image_copy(),
                &input,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE.width * 4),
                    rows_per_image: Some(SIZE.height),
                },
                SIZE,
            );
            self.current_background = Some(req.underlay);
        }

        let mut encoder = self.device.create_command_encoder(&Default::default());
        let frame = Frame {
            content: &self.source_view,
            target: &self.target_view,
            size: (SIZE.width, SIZE.height),
            scale: req.dpr,
            content_changed: changed,
        };
        self.renderer.render(
            &self.device,
            &self.queue,
            &mut encoder,
            &frame,
            &req.scene(),
        );
        let row_bytes = req.width * 4;
        let stride = row_bytes.div_ceil(256) * 256;
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: PAD,
                    y: PAD,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(req.height),
                },
            },
            wgpu::Extent3d {
                width: req.width,
                height: req.height,
                depth_or_array_layers: 1,
            },
        );
        let submitted = self.queue.submit([encoder.finish()]);
        let submitted_at = Instant::now();
        let size = u64::from(stride) * u64::from(req.height);
        let staging = self.staging.slice(..size);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        staging.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(submitted),
            timeout: Some(Duration::from_secs(5)),
        })?;
        rx.recv_timeout(Duration::from_secs(2))??;
        let completed_at = Instant::now();
        let data = staging.get_mapped_range()?;
        let mut tile = Vec::with_capacity((row_bytes * req.height) as usize);
        for (y, row) in data.chunks_exact(stride as usize).enumerate() {
            for (x, px) in row[..row_bytes as usize].chunks_exact(4).enumerate() {
                let coverage = f32::from(px[3]) / 255.0;
                if px[3] == 0 || px[3] == 255 {
                    tile.extend_from_slice(px);
                    continue;
                }
                // Remove the tone plate copied by upstream's composite. Qt
                // replaces it with the actual local underlayer when painting.
                let bg = req.underlay.pixel(PAD + x as u32, PAD + y as u32);
                for i in 0..3 {
                    let value = (decode(px[i]) - decode(bg[i]) * (1.0 - coverage)) / coverage;
                    tile.push(encode(value));
                }
                tile.push(px[3]);
            }
        }
        drop(data);
        self.staging.unmap();
        writer.write_all(&tile)?;
        writer.flush()?;
        if std::env::var_os("DC_OPTICAL_TRACE").is_some() {
            eprintln!(
                "optical tile={}x{} submit_to_map_ms={:.3} full_ms={:.3}",
                req.width,
                req.height,
                (completed_at - submitted_at).as_secs_f64() * 1000.0,
                start.elapsed().as_secs_f64() * 1000.0
            );
        }
        Ok(())
    }
}

fn decode(n: u8) -> f32 {
    let x = f32::from(n) / 255.0;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(n: f32) -> u8 {
    let x = n.clamp(0.0, 1.0);
    let srgb = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round() as u8
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut requested_adapter: Option<String> = None;
    let mut check = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--list-adapters" {
            println!("{}", list_adapters_json());
            return Ok(());
        } else if arg == "--check" {
            check = true;
        } else if arg == "--adapter" {
            requested_adapter = args.next();
        }
    }

    if check {
        Worker::new(requested_adapter.as_deref())?;
        return Ok(());
    }

    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let Some(first) = Request::read(&mut input)? else {
        return Ok(());
    };
    let mut worker = Worker::new(requested_adapter.as_deref())?;
    worker.render(first, &mut output)?;
    trace("first-tile");
    while let Some(request) = Request::read(&mut input)? {
        worker.render(request, &mut output)?;
    }
    Ok(())
}
