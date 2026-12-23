//! Draws the program picture into the stage's effect slot: the GPU compositor's own texture when
//! it lives on the window's device, else a texture refreshed from the CPU compositor's frames.
//! It also lends the window's device to the engine, and takes it back when Rune gives it up.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rune::compose::{Compositor, CpuFrame, DeviceKey, Frame};
use rune_gpu as wgpu;

use super::Studio;
use crate::engine::Shared;
use crate::gpu_compositor::Gpu;
use crate::video::SharedImage;

/// The effect slot the program is drawn in.
pub const SLOT: u32 = 1;

/// Preview pacing, measured over one-second windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct PreviewReport {
    /// Program frames shown per second.
    pub fps: f32,
    /// UI frames per second.
    pub ui_fps: f32,
    /// Compositor frames the UI never showed.
    pub missed: u64,
    /// Longest wait between two shown frames.
    pub worst_gap_ms: f32,
    pub upload_ms: f32,
    pub ui_ms: f32,
    /// Longest gap between two UI frames (includes waiting for vsync / present).
    pub worst_ui_gap_ms: f32,
}

struct Stats {
    window: Instant,
    ui_frames: u32,
    uploads: u32,
    missed: u64,
    worst_gap: f32,
    worst_ui_gap: f32,
    upload_ms: f32,
    ui_ms: f32,
    last_upload: Instant,
    last_ui: Instant,
}

impl Stats {
    fn new(last_upload: Instant, now: Instant) -> Stats {
        Stats { window: now, ui_frames: 0, uploads: 0, missed: 0, worst_gap: 0.0, worst_ui_gap: 0.0, upload_ms: 0.0, ui_ms: 0.0, last_upload, last_ui: now }
    }

    /// Call once per UI frame with the time the frame's work took; a report every second.
    fn ui_frame(&mut self, ui_ms: f32) -> Option<PreviewReport> {
        let now = Instant::now();
        self.worst_ui_gap = self.worst_ui_gap.max((now - self.last_ui).as_secs_f32() * 1000.0);
        self.last_ui = now;
        self.ui_frames += 1;
        self.ui_ms += ui_ms;
        let el = (now - self.window).as_secs_f32();
        if el < 1.0 {
            return None;
        }
        let report = PreviewReport {
            fps: self.uploads as f32 / el,
            ui_fps: self.ui_frames as f32 / el,
            missed: self.missed,
            worst_gap_ms: self.worst_gap,
            upload_ms: if self.uploads > 0 { self.upload_ms / self.uploads as f32 } else { 0.0 },
            ui_ms: self.ui_ms / self.ui_frames.max(1) as f32,
            worst_ui_gap_ms: self.worst_ui_gap,
        };
        if std::env::var_os("LB_PERF").is_some() {
            log::info!("preview: {report:?}");
        }
        *self = Stats::new(self.last_upload, now);
        Some(report)
    }

    fn uploaded(&mut self, skipped: u64, ms: f32) {
        let now = Instant::now();
        self.worst_gap = self.worst_gap.max((now - self.last_upload).as_secs_f32() * 1000.0);
        self.last_upload = now;
        self.uploads += 1;
        self.missed += skipped;
        self.upload_ms += ms;
    }
}

const PAINT: &str = r#"
// Where the slot is in the pass's target, in pixels, and whether to write sRGB-encoded colours.
struct Place { rect: vec4<f32>, viewport: vec2<f32>, encoded: f32, pad: f32 }
var<immediate> place: Place;
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;

struct Out { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u));
    let at = (place.rect.xy + corner * place.rect.zw) / place.viewport * 2.0 - 1.0;
    return Out(vec4<f32>(at.x, -at.y, 0.0, 1.0), corner);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    // The program is an sRGB texture, so this is linear light.
    let c = clamp(textureSample(image, filtering, in.uv).rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    let low = c * 12.92;
    let high = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    let encoded = select(high, low, c <= vec3<f32>(0.0031308));
    return vec4<f32>(select(c, encoded, place.encoded > 0.5), 1.0);
}
"#;

/// What the painter keeps on one device.
struct Painter {
    module: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Pipelines by the pass's format: a layer's differs from the window's.
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    /// The GPU compositor's program: (generation, bind group).
    program: Option<(u64, wgpu::BindGroup)>,
    /// The CPU compositor's program, uploaded here.
    upload: Option<(wgpu::Texture, wgpu::BindGroup, u32, u32)>,
}

impl Painter {
    fn new(device: &wgpu::Device) -> Painter {
        rune::gpu::register_wgsl_compiler();
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
        Painter {
            module: device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("stage"), source: wgpu::ShaderSource::Wgsl(PAINT.into()) }),
            layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("stage"),
                entries: &[
                    entry(
                        0,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    ),
                    entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                ],
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() }),
            pipelines: HashMap::new(),
            program: None,
            upload: None,
        }
    }

    fn group(&self, device: &wgpu::Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stage"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        })
    }

    fn pipeline(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        let (module, layout) = (&self.module, &self.layout);
        self.pipelines.entry(format).or_insert_with(|| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("stage"), bind_group_layouts: &[Some(layout)], immediate_size: 32 });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("stage"),
                layout: Some(&layout),
                vertex: wgpu::VertexState { module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
                fragment: Some(wgpu::FragmentState { module, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(format.into())] }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, img: &SharedImage) {
        let (w, h) = (img.width, img.height);
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        if !matches!(self.upload, Some((_, _, tw, th)) if tw == w && th == h) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("program"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let group = self.group(device, &texture.create_view(&wgpu::TextureViewDescriptor::default()));
            self.upload = Some((texture, group, w, h));
        }
        let Some((texture, ..)) = &self.upload else { return };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &img.data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
            size,
        );
    }
}

/// The window's compositor.
pub struct Screen {
    shared: Arc<Shared>,
    report: Arc<Mutex<PreviewReport>>,
    stats: Stats,
    /// The device `painter` was made on (and that the engine was lent).
    device: Option<DeviceKey>,
    painter: Option<Painter>,
    seq: u64,
}

impl Screen {
    pub fn new(shared: Arc<Shared>, report: Arc<Mutex<PreviewReport>>) -> Screen {
        let now = Instant::now();
        Screen { shared, report, stats: Stats::new(now, now), device: None, painter: None, seq: 0 }
    }

    /// A program frame newer than the one on screen: how many were skipped since.
    fn newer(&mut self) -> Option<u64> {
        let seq = self.shared.program_seq.load(Ordering::Relaxed);
        if seq == self.seq {
            return None;
        }
        let skipped = seq.saturating_sub(self.seq + 1);
        self.seq = seq;
        Some(skipped)
    }

    fn finish(&mut self, ui_ms: f64) {
        if let Some(r) = self.stats.ui_frame(ui_ms as f32) {
            *self.report.lock() = r;
        }
    }

    /// Snapshots draw a handful of frames at once: give the engine time to make its first.
    fn await_first_frame(&self, ready: impl Fn(&Shared) -> bool) {
        if !rune::is_headless() || self.seq > 0 {
            return;
        }
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until && !ready(&self.shared) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Compositor<Studio> for Screen {
    fn features(&self) -> wgpu::Features {
        wgpu::Features::IMMEDIATES
    }

    fn render(&mut self, f: &mut Frame<'_, Studio>) {
        let (device, queue) = (f.device, f.queue);
        let key = f.device_key();
        if self.device != Some(key) {
            self.painter = None;
            self.device = Some(key);
            if let Some(handle) = f.gpu_handle() {
                let name = crate::gpu::in_use().unwrap_or_else(|| "GPU".into());
                *self.shared.gpu.lock() = Some(Gpu::window(handle, name));
            }
        }
        self.await_first_frame(|s| s.program_gpu.lock().is_some());
        let newer = self.newer();
        let t0 = Instant::now();
        let painter = self.painter.get_or_insert_with(|| Painter::new(device));
        let program = self.shared.program_gpu.lock().clone().filter(|p| p.device == Some(key));
        if let Some(p) = &program {
            if painter.program.as_ref().is_none_or(|(g, _)| *g != p.generation) {
                painter.program = Some((p.generation, painter.group(device, &p.view)));
            }
            painter.upload = None;
        } else {
            painter.program = None;
            let img = if newer.is_some() || painter.upload.is_none() { self.shared.program.lock().clone() } else { None };
            if let Some(img) = img {
                painter.upload(device, queue, &img);
            }
        }
        if let Some(skipped) = newer {
            self.stats.uploaded(skipped, t0.elapsed().as_secs_f32() * 1000.0);
        }
        let group = painter.program.as_ref().map(|p| p.1.clone()).or_else(|| painter.upload.as_ref().map(|u| u.1.clone()));
        let clear = f.rt.clear_color();
        f.prepare_ui();
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            let (true, Some(group)) = (site.mark == SLOT, &group) else { return };
            let [x, y, w, h] = site.instance.rect;
            let place = [x - site.origin[0], y - site.origin[1], w, h, site.size[0] as f32, site.size[1] as f32, if site.srgb_blend { 1.0 } else { 0.0 }, 0.0f32];
            let mut bytes = [0u8; 32];
            for (to, v) in bytes.chunks_exact_mut(4).zip(place) {
                to.copy_from_slice(&v.to_ne_bytes());
            }
            pass.set_pipeline(painter.pipeline(device, site.format));
            pass.set_bind_group(0, group, &[]);
            pass.set_immediates(0, &bytes);
            pass.draw(0..4, 0..1);
        });
        self.finish(f.update_ms);
    }

    fn supports_cpu(&self) -> bool {
        true
    }

    /// Without a usable GPU the whole window is painted on the CPU, the program too.
    fn render_cpu(&mut self, f: &mut CpuFrame<'_, Studio>) {
        self.await_first_frame(|s| s.program.lock().is_some());
        let newer = self.newer();
        let t0 = Instant::now();
        let img = self.shared.program.lock().clone();
        // A frame that turns out to need the GPU is drawn again by `render`.
        let _ = f.draw_ui_with(&mut |site| {
            let (true, Some(img)) = (site.mark == SLOT, &img) else { return };
            let [x, y, w, h] = site.instance.rect;
            let [sx, sy, sw, sh] = site.scissor;
            for ty in sy..sy + sh {
                let v = (site.origin[1] + ty as f32 + 0.5 - y) / h;
                if !(0.0..1.0).contains(&v) {
                    continue;
                }
                let row = (v * img.height as f32) as usize * img.width as usize;
                for tx in sx..sx + sw {
                    let u = (site.origin[0] + tx as f32 + 0.5 - x) / w;
                    if !(0.0..1.0).contains(&u) {
                        continue;
                    }
                    let at = (row + (u * img.width as f32) as usize) * 4;
                    if let Some(&[r, g, b]) = img.data.get(at..at + 3).and_then(|p| p.first_chunk::<3>()) {
                        site.target.write_bgra(tx, ty, [b, g, r, 255]);
                    }
                }
            }
        });
        if let Some(skipped) = newer {
            self.stats.uploaded(skipped, t0.elapsed().as_secs_f32() * 1000.0);
        }
        self.finish(f.update_ms);
    }

    fn release_gpu(&mut self) {
        self.painter = None;
        self.device = None;
        self.shared.release_gpu();
    }

    /// With vsync on, redraw on every vertical blank and show the newest program frame each time;
    /// otherwise the engine wakes the window with each frame.
    fn animating(&self) -> bool {
        self.shared.ui_paced.load(Ordering::Relaxed)
    }
}
