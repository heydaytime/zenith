use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::globals::{Samplers, globals_layout};
use crate::texture::memory::{MemoryCategory, MemoryTracker, TrackedBuffer, TrackedTexture};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionalFeature {
    TimestampQuery,
    TextureCompressionBc,
    TextureCompressionAstc,
    TextureCompressionEtc2,
    Rg11b10UfloatRenderable,
    Float32Filterable,
    Float32Blendable,
    IndirectFirstInstance,
}

impl OptionalFeature {
    pub const ALL: [Self; 8] = [
        Self::TimestampQuery,
        Self::TextureCompressionBc,
        Self::TextureCompressionAstc,
        Self::TextureCompressionEtc2,
        Self::Rg11b10UfloatRenderable,
        Self::Float32Filterable,
        Self::Float32Blendable,
        Self::IndirectFirstInstance,
    ];

    pub const fn wgpu(self) -> wgpu::Features {
        match self {
            Self::TimestampQuery => wgpu::Features::TIMESTAMP_QUERY,
            Self::TextureCompressionBc => wgpu::Features::TEXTURE_COMPRESSION_BC,
            Self::TextureCompressionAstc => wgpu::Features::TEXTURE_COMPRESSION_ASTC,
            Self::TextureCompressionEtc2 => wgpu::Features::TEXTURE_COMPRESSION_ETC2,
            Self::Rg11b10UfloatRenderable => wgpu::Features::RG11B10UFLOAT_RENDERABLE,
            Self::Float32Filterable => wgpu::Features::FLOAT32_FILTERABLE,
            Self::Float32Blendable => wgpu::Features::FLOAT32_BLENDABLE,
            Self::IndirectFirstInstance => wgpu::Features::INDIRECT_FIRST_INSTANCE,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::TimestampQuery => "timestamp-query",
            Self::TextureCompressionBc => "texture-compression-bc",
            Self::TextureCompressionAstc => "texture-compression-astc",
            Self::TextureCompressionEtc2 => "texture-compression-etc2",
            Self::Rg11b10UfloatRenderable => "rg11b10ufloat-renderable",
            Self::Float32Filterable => "float32-filterable",
            Self::Float32Blendable => "float32-blendable",
            Self::IndirectFirstInstance => "indirect-first-instance",
        }
    }
}

pub const RAY_FEATURES: wgpu::Features = wgpu::Features::EXPERIMENTAL_RAY_QUERY
    .union(wgpu::Features::TEXTURE_BINDING_ARRAY)
    .union(wgpu::Features::PARTIALLY_BOUND_BINDING_ARRAY)
    .union(wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING);

#[derive(Clone, Debug, thiserror::Error)]
pub enum GpuFault {
    #[error("GPU device lost ({reason}): {message}")]
    DeviceLost { reason: String, message: String },
    #[error("uncaptured GPU error: {0}")]
    Uncaptured(String),
    #[error("pipeline `{label}` did not compile: {message}")]
    Pipeline { label: String, message: String },
}

#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    #[error("no suitable GPU adapter: {0}")]
    Adapter(#[from] wgpu::RequestAdapterError),
    #[error("GPU device request failed: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    #[error("{name} cannot trace rays in hardware")]
    NoRays { name: String },
}

#[derive(Clone, Debug)]
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub globals_layout: wgpu::BindGroupLayout,
    pub samplers: Samplers,
    info: wgpu::AdapterInfo,
    memoryless: bool,
    features: wgpu::Features,
    limits: wgpu::Limits,
    hdr_format: wgpu::TextureFormat,
    msaa_hdr_format: wgpu::TextureFormat,
    memory: MemoryTracker,
    fault: Arc<Mutex<Option<GpuFault>>>,
    pub(crate) compiling: Arc<AtomicUsize>,
}

impl Gpu {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn native_instance() -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::METAL | wgpu::Backends::VULKAN;
        wgpu::Instance::new(desc)
    }

    #[cfg(target_arch = "wasm32")]
    pub fn web_instance() -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::BROWSER_WEBGPU;
        wgpu::Instance::new(desc)
    }

    pub async fn request(
        instance: wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, GpuError> {
        Self::request_with_power(
            instance,
            compatible_surface,
            wgpu::PowerPreference::HighPerformance,
        )
        .await
    }

    pub async fn request_with_power(
        instance: wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
        power_preference: wgpu::PowerPreference,
    ) -> Result<Self, GpuError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference,
                force_fallback_adapter: false,
                compatible_surface,
                apply_limit_buckets: false,
            })
            .await?;
        Self::open(
            instance,
            adapter,
            wgpu::Features::empty(),
            wgpu::ExperimentalFeatures::disabled(),
        )
        .await
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn request_traced(
        instance: wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
        experimental: wgpu::ExperimentalFeatures,
    ) -> Result<Self, GpuError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface,
                apply_limit_buckets: false,
            })
            .await?;
        if !adapter.features().contains(RAY_FEATURES) {
            return Err(GpuError::NoRays {
                name: adapter.get_info().name,
            });
        }
        Self::open(instance, adapter, RAY_FEATURES, experimental).await
    }

    async fn open(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        mut requested: wgpu::Features,
        experimental_features: wgpu::ExperimentalFeatures,
    ) -> Result<Self, GpuError> {
        let offered = adapter.features();
        let averaged = requested.contains(RAY_FEATURES);
        for feature in OptionalFeature::ALL {
            if averaged && feature == OptionalFeature::Rg11b10UfloatRenderable {
                continue;
            }
            if offered.contains(feature.wgpu()) {
                requested |= feature.wgpu();
            }
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("zenith"),
                required_features: requested,
                required_limits: adapter.limits(),
                experimental_features,
                ..Default::default()
            })
            .await?;
        Ok(Self::of(instance, adapter, device, queue))
    }

    pub fn of(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Self {
        let fault = Arc::new(Mutex::new(None));
        install_fault_handlers(&device, &fault);
        let features = device.features();
        let hdr_format = choose_hdr_format(&adapter, features, HDR_FLAGS);
        let msaa_hdr_format = choose_hdr_format(&adapter, features, MSAA_HDR_FLAGS);
        let globals_layout = globals_layout(&device);
        let samplers = Samplers::new(&device);
        let info = adapter.get_info();
        Self {
            memoryless: info.transient_saves_memory == Some(true),
            info,
            limits: device.limits(),
            instance,
            adapter,
            device,
            queue,
            globals_layout,
            samplers,
            features,
            hdr_format,
            msaa_hdr_format,
            memory: MemoryTracker::default(),
            fault,
            compiling: Arc::default(),
        }
    }

    pub fn info(&self) -> &wgpu::AdapterInfo {
        &self.info
    }

    pub fn description(&self) -> String {
        let mut text = format!("{:?}", self.info.backend);
        for part in [&self.info.name, &self.info.driver, &self.info.driver_info] {
            if !part.is_empty() {
                text.push_str(" / ");
                text.push_str(part);
            }
        }
        text
    }

    pub fn features(&self) -> wgpu::Features {
        self.features
    }

    pub fn has(&self, feature: OptionalFeature) -> bool {
        self.features.contains(feature.wgpu())
    }

    pub fn traces(&self) -> bool {
        self.features.contains(RAY_FEATURES)
    }

    pub fn granted(&self) -> impl Iterator<Item = OptionalFeature> + '_ {
        OptionalFeature::ALL
            .into_iter()
            .filter(|feature| self.has(*feature))
    }

    pub fn limits(&self) -> &wgpu::Limits {
        &self.limits
    }

    pub fn memoryless_attachments(&self) -> bool {
        self.memoryless
    }

    #[cfg(target_arch = "wasm32")]
    #[must_use]
    pub fn with_memoryless_attachments(self, memoryless: bool) -> Self {
        Self { memoryless, ..self }
    }

    pub fn hdr_format(&self) -> wgpu::TextureFormat {
        self.hdr_format
    }

    pub fn msaa_hdr_format(&self) -> wgpu::TextureFormat {
        self.msaa_hdr_format
    }

    pub fn format_features(&self, format: wgpu::TextureFormat) -> wgpu::TextureFormatFeatures {
        self.adapter.get_texture_format_features(format)
    }

    pub fn memory(&self) -> &MemoryTracker {
        &self.memory
    }

    pub fn check(&self) -> Result<(), GpuFault> {
        let slot = self.fault.lock().unwrap_or_else(PoisonError::into_inner);
        match slot.as_ref() {
            Some(fault) => Err(fault.clone()),
            None => Ok(()),
        }
    }

    pub fn compiling(&self) -> usize {
        self.compiling.load(Ordering::Relaxed)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn record(&self, fault: GpuFault) {
        record_fault(&self.fault, fault);
    }

    pub fn wait_idle(&self) -> Result<(), wgpu::PollError> {
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map(drop)
    }

    pub fn buffer(
        &self,
        label: &str,
        size: u64,
        usage: wgpu::BufferUsages,
        category: MemoryCategory,
    ) -> TrackedBuffer {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        });
        TrackedBuffer::new(buffer, self.memory.register(category, size))
    }

    pub fn uniform_buffer<T: bytemuck::Pod>(&self, label: &str) -> TrackedBuffer {
        self.buffer(
            label,
            std::mem::size_of::<T>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            MemoryCategory::Buffers,
        )
    }

    pub fn buffer_init(
        &self,
        label: &str,
        contents: &[u8],
        usage: wgpu::BufferUsages,
        category: MemoryCategory,
    ) -> TrackedBuffer {
        let tracked = self.buffer(
            label,
            contents.len() as u64,
            usage | wgpu::BufferUsages::COPY_DST,
            category,
        );
        self.queue.write_buffer(&tracked, 0, contents);
        tracked
    }

    pub fn texture(
        &self,
        desc: &wgpu::TextureDescriptor<'_>,
        category: MemoryCategory,
    ) -> TrackedTexture {
        let texture = self.device.create_texture(desc);
        let memoryless = desc
            .usage
            .contains(wgpu::TextureUsages::TRANSIENT_ATTACHMENT)
            && self.memoryless_attachments();
        let bytes = if memoryless {
            0
        } else {
            crate::texture::texture_bytes(desc)
        };
        TrackedTexture::new(texture, self.memory.register(category, bytes))
    }
}

fn install_fault_handlers(device: &wgpu::Device, fault: &Arc<Mutex<Option<GpuFault>>>) {
    let lost = Arc::clone(fault);
    device.set_device_lost_callback(move |reason, message| {
        record_fault(
            &lost,
            GpuFault::DeviceLost {
                reason: format!("{reason:?}"),
                message,
            },
        );
    });
    let uncaptured = Arc::clone(fault);
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        record_fault(&uncaptured, GpuFault::Uncaptured(error.to_string()));
    }));
}

fn record_fault(slot: &Mutex<Option<GpuFault>>, fault: GpuFault) {
    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
    if slot.is_none() {
        *slot = Some(fault);
    }
}

const HDR_FLAGS: wgpu::TextureFormatFeatureFlags =
    wgpu::TextureFormatFeatureFlags::FILTERABLE.union(wgpu::TextureFormatFeatureFlags::BLENDABLE);
const MSAA_HDR_FLAGS: wgpu::TextureFormatFeatureFlags = HDR_FLAGS
    .union(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4)
    .union(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE);

fn choose_hdr_format(
    adapter: &wgpu::Adapter,
    features: wgpu::Features,
    needed: wgpu::TextureFormatFeatureFlags,
) -> wgpu::TextureFormat {
    let compact = wgpu::TextureFormat::Rg11b10Ufloat;
    let support = adapter.get_texture_format_features(compact);
    let renderable = features.contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE)
        && support
            .allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
        && support.flags.contains(needed);
    if renderable {
        compact
    } else {
        wgpu::TextureFormat::Rgba16Float
    }
}
