use zenith_core::assets::{
    AssetServer, ImageMime, ImageSource, LayerHandle, LayerRequest, LayerState, LoadState,
    TextureHandle, TextureOptions,
};
use zenith_core::texture::memory::{MemoryCategory, TrackedTexture};
use zenith_core::{Gpu, ZenithError, wgpu};

const PNG: &[u8] = include_bytes!("probe.png");
const WEBP: &[u8] = include_bytes!("probe.webp");
const LAYER: u32 = 1;
const ORIGIN: [u32; 2] = [2, 1];

#[derive(Debug)]
struct Loaded {
    png: TextureHandle,
    webp: TextureHandle,
    color: TextureHandle,
    layers: TrackedTexture,
    layer: LayerHandle,
    revision: Option<u64>,
}

#[derive(Debug)]
pub struct Probe {
    layout: wgpu::BindGroupLayout,
    loaded: Option<Loaded>,
    ready: u32,
}

fn load(gpu: &Gpu, assets: &mut AssetServer) -> Loaded {
    let layers = gpu.texture(
        &wgpu::TextureDescriptor {
            label: Some("atlas.probe_layers"),
            size: wgpu::Extent3d {
                width: 8,
                height: 4,
                depth_or_array_layers: 2,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        },
        MemoryCategory::Textures,
    );
    let layer = assets.load_layer(LayerRequest {
        source: ImageSource::Bytes {
            label: "probe.webp layer".to_owned(),
            bytes: WEBP.to_vec(),
            mime: ImageMime::Webp,
        },
        texture: &layers,
        layer: LAYER,
        origin: ORIGIN,
        priority: 0,
    });
    Loaded {
        png: assets.load_texture_bytes(
            "probe.png",
            PNG.to_vec(),
            "image/png",
            TextureOptions::DATA,
        ),
        webp: assets.load_texture_bytes(
            "probe.webp",
            WEBP.to_vec(),
            "image/webp",
            TextureOptions::NORMAL,
        ),
        color: assets.load_texture_bytes(
            "probe colour",
            PNG.to_vec(),
            "image/png",
            TextureOptions::COLOR,
        ),
        layers,
        layer,
        revision: None,
    }
}

impl Probe {
    pub fn new(layout: wgpu::BindGroupLayout) -> Self {
        Self {
            layout,
            loaded: None,
            ready: 0,
        }
    }

    pub fn ready_count(&self) -> u32 {
        self.ready
    }

    pub fn update(
        &mut self,
        gpu: &Gpu,
        assets: &mut AssetServer,
        wanted: bool,
        group: &mut Option<wgpu::BindGroup>,
    ) -> Result<(), ZenithError> {
        if !wanted {
            *group = None;
            return Ok(());
        }
        let loaded = self.loaded.get_or_insert_with(|| load(gpu, assets));
        if let Some(error) = assets.layer_error(loaded.layer) {
            return Err(error.clone().into());
        }
        let layer_ready = assets.layer_state(loaded.layer) == Some(LayerState::Ready);
        self.ready = [loaded.png, loaded.webp, loaded.color]
            .into_iter()
            .filter(|handle| assets.texture_state(*handle) == LoadState::Ready)
            .count() as u32
            + u32::from(layer_ready);
        if loaded.revision == Some(assets.revision()) && group.is_some() {
            return Ok(());
        }
        loaded.revision = Some(assets.revision());
        let layers = loaded.layers.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let entry = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        *group = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atlas.probe"),
            layout: &self.layout,
            entries: &[
                entry(0, assets.texture(loaded.png)),
                entry(1, assets.texture(loaded.webp)),
                entry(2, assets.texture(loaded.color)),
                entry(3, &layers),
            ],
        }));
        Ok(())
    }
}
