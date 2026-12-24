//! Places and mixes layers on the graphics card. The processor's compositor in `reframe-engine` is
//! the reference: the same numbers and formulas, compared in `tests/reference.rs`.
//!
//! There may be no card, a card that is too weak, or one that is taken away in the middle of the work (a driver
//! update, an external card that is unplugged). [`Gpu::open`] and [`Gpu::draw`] say so, the canvas is
//! then as it was, and the caller draws with the processor.

mod sample;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use reframe_engine::{BlendMode, EngineError, Sampling, Transform};
use reframe_frame::{Light, Raster};
use wgpu::util::DeviceExt as _;

pub use sample::CardSample;

/// A picture that takes longer than this never comes: the driver hangs.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    #[error("no usable graphics card: {0}")]
    None(String),
    #[error("the graphics card stopped working: {0}")]
    Lost(String),
    #[error("the picture is too large for this graphics card")]
    TooLarge,
    #[error(transparent)]
    Engine(#[from] EngineError),
}

/// One picture to lay on the canvas.
#[derive(Debug, Clone)]
pub struct Layer<S> {
    pub picture: Arc<Raster<S>>,
    pub transform: Transform,
    pub mode: BlendMode,
    /// 0 to 1.
    pub opacity: f32,
}

/// Buffers of the last picture. Most pictures have the size of the one before.
#[derive(Default)]
struct Kept {
    canvas: Option<(u64, wgpu::Buffer, wgpu::Buffer)>,
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    name: String,
    lost: Arc<AtomicBool>,
    kept: Mutex<Kept>,
}

fn lost(error: impl std::fmt::Display) -> GpuError {
    GpuError::Lost(error.to_string())
}

impl Gpu {
    /// The fastest graphics card. A driver that calculates on the processor is not one.
    pub fn open() -> Result<Gpu, GpuError> {
        pollster::block_on(Gpu::find())
    }

    async fn find() -> Result<Gpu, GpuError> {
        let none = |error: &dyn std::fmt::Display| GpuError::None(error.to_string());
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let wish = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let adapter = instance.request_adapter(&wish).await;
        let adapter = adapter.map_err(|e| none(&e))?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu {
            return Err(GpuError::None(format!("{} is no card", info.name)));
        }
        let descriptor = wgpu::DeviceDescriptor {
            // Large pictures need large buffers; the card says how large.
            required_limits: adapter.limits(),
            ..Default::default()
        };
        let device = adapter.request_device(&descriptor).await;
        let (device, queue) = device.map_err(|e| none(&e))?;
        let gone = Arc::new(AtomicBool::new(false));
        let mark = Arc::clone(&gone);
        device.set_device_lost_callback(move |_, _| mark.store(true, Ordering::Release));
        let mark = Arc::clone(&gone);
        // The default handler ends the program.
        device.on_uncaptured_error(Arc::new(move |_| mark.store(true, Ordering::Release)));
        let shader = device.create_shader_module(wgpu::include_wgsl!("place.wgsl"));
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("place"),
            layout: None,
            module: &shader,
            entry_point: Some("place"),
            compilation_options: Default::default(),
            cache: None,
        });
        if gone.load(Ordering::Acquire) {
            return Err(GpuError::None(format!(
                "{} cannot run our program",
                info.name
            )));
        }
        Ok(Gpu {
            device,
            queue,
            pipeline,
            name: format!("{} ({})", info.name, info.backend),
            lost: gone,
            kept: Mutex::default(),
        })
    }

    /// The card failed or was taken away. It does not come back; a new [`Gpu::open`] may find one.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Lays `layers` on `canvas`, the first at the bottom, as `transform_frame` and `composite_in`
    /// would one after the other. After an error `canvas` is unchanged.
    pub fn draw<S: CardSample>(
        &self,
        canvas: &mut Raster<S>,
        layers: &[Layer<S>],
        light: Light,
    ) -> Result<(), GpuError> {
        let size = (canvas.width(), canvas.height());
        let bytes = size_of_val(canvas.data()) as u64;
        let limits = self.device.limits();
        let largest = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let fits = |bytes: u64| bytes <= largest;
        let pictures = layers.iter().map(|l| size_of_val(l.picture.data()) as u64);
        if !fits(bytes) || !pictures.into_iter().all(fits) {
            return Err(GpuError::TooLarge);
        }
        let settings = layers
            .iter()
            .map(|layer| settings(layer, size, light))
            .collect::<Result<Vec<_>, _>>()?;

        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let (drawn, read) = match kept.canvas.take() {
            Some((of, drawn, read)) if of == bytes => (drawn, read),
            _ => {
                use wgpu::BufferUsages as Use;
                (
                    self.buffer(
                        "canvas",
                        bytes,
                        Use::STORAGE | Use::COPY_DST | Use::COPY_SRC,
                    ),
                    self.buffer("result", bytes, Use::MAP_READ | Use::COPY_DST),
                )
            }
        };
        self.upload(&drawn, canvas);

        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (layer, settings) in layers.iter().zip(&settings) {
            let source = self.source(&layer.picture);
            let numbers = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("layer"),
                    contents: settings,
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let entry = |binding, buffer: &'_ wgpu::Buffer| (binding, buffer.clone());
            let buffers = [entry(0, &numbers), entry(1, &source), entry(2, &drawn)];
            let entries = buffers
                .each_ref()
                .map(|(binding, buffer)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: buffer.as_entire_binding(),
                });
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(size.0.div_ceil(8), size.1.div_ceil(8), 1);
        }
        encoder.copy_buffer_to_buffer(&drawn, 0, &read, 0, bytes);
        let work = self.queue.submit([encoder.finish()]);

        let (done, answer) = mpsc::channel();
        read.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = done.send(result);
        });
        let wait = wgpu::PollType::Wait {
            submission_index: work,
            timeout: Some(PATIENCE),
        };
        self.device.poll(wait).map_err(lost)?;
        let answer = answer.recv_timeout(PATIENCE).map_err(lost)?;
        answer.map_err(lost)?;
        if self.lost.load(Ordering::Acquire) {
            return Err(lost("the device is gone"));
        }
        let mapped = read.get_mapped_range(..).map_err(lost)?;
        S::load(&mapped, canvas.data_mut());
        drop(mapped);
        read.unmap();
        kept.canvas = Some((bytes, drawn, read));
        Ok(())
    }

    fn buffer(&self, label: &str, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    fn upload<S: CardSample>(&self, to: &wgpu::Buffer, picture: &Raster<S>) {
        self.queue.write_buffer(to, 0, &S::bytes(picture.data()));
    }

    fn source<S: CardSample>(&self, picture: &Raster<S>) -> wgpu::Buffer {
        use wgpu::BufferUsages as Use;
        let size = size_of_val(picture.data()) as u64;
        let buffer = self.buffer("source", size, Use::STORAGE | Use::COPY_DST);
        self.upload(&buffer, picture);
        buffer
    }
}

/// `struct Layer` of the shader.
fn settings<S: CardSample>(
    layer: &Layer<S>,
    canvas: (u32, u32),
    light: Light,
) -> Result<Vec<u8>, GpuError> {
    if !(0.0..=1.0).contains(&layer.opacity) {
        return Err(GpuError::Engine(EngineError::OutOfRange {
            field: "opacity",
            min: 0.0,
            max: 1.0,
        }));
    }
    let size = (layer.picture.width(), layer.picture.height());
    let at = layer.transform.place(size, canvas.0, canvas.1)?;
    let mode = BlendMode::ALL.iter().position(|mode| *mode == layer.mode);
    let linear = light == Light::Linear && layer.mode.light() == Light::Linear;
    let mut out = Vec::with_capacity(128);
    let mut word = |bytes: [u8; 4]| out.extend_from_slice(&bytes);
    for v in [canvas.0, canvas.1, size.0, size.1] {
        word(v.to_ne_bytes());
    }
    for v in [at.x0, at.y0, at.x1, at.y1] {
        word((v as i32).to_ne_bytes());
    }
    let pairs = [
        at.anchor,
        at.origin,
        [at.sin, at.cos],
        at.inv_scale,
        at.abs_scale,
    ];
    for v in pairs.into_iter().flatten() {
        word((v as f32).to_ne_bytes());
    }
    let shift = at.shift.unwrap_or_default();
    for v in [shift.0, shift.1] {
        word((v as i32).to_ne_bytes());
    }
    let sampling = match at.sampling {
        Sampling::Nearest => 0u32,
        Sampling::Bilinear => 1,
        Sampling::Bicubic => 2,
    };
    for v in [
        u32::from(at.shift.is_some()),
        sampling,
        mode.unwrap_or_default() as u32,
        u32::from(linear),
    ] {
        word(v.to_ne_bytes());
    }
    word(layer.opacity.to_ne_bytes());
    word(S::CEILING.to_ne_bytes());
    word(u32::from(S::HALF).to_ne_bytes());
    word(0u32.to_ne_bytes());
    Ok(out)
}
