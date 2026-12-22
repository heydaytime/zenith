use zenith_core::pipeline::{RenderPipeline, StillCompiling};
use zenith_core::{Gpu, shader, wgpu};

use crate::budget::PageGeometry;

const SOURCE: &str = include_str!("finalize.wgsl");
pub const RAW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub fn constants(geometry: PageGeometry) -> String {
    format!(
        "const PAGE_BORDER: i32 = {};\nconst PAGE_TILE: i32 = {};\n",
        geometry.border, geometry.tile_px
    )
}

pub const NEIGHBORS: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strip {
    pub source: [u32; 2],
    pub dest: [u32; 2],
    pub size: [u32; 2],
}

pub fn strip(geometry: PageGeometry, mip: u32, dx: i32, dy: i32) -> Strip {
    let tile = geometry.tile_at(mip);
    let border = geometry.border_at(mip);
    let axis = |delta: i32| match delta {
        -1 => (tile, 0, border),
        0 => (border, border, tile),
        _ => (border, border + tile, border),
    };
    let (sx, dx, w) = axis(dx);
    let (sy, dy, h) = axis(dy);
    Strip {
        source: [sx, sy],
        dest: [dx, dy],
        size: [w, h],
    }
}

#[derive(Debug)]
pub struct Finisher {
    layout: wgpu::BindGroupLayout,
    fill: RenderPipeline,
    down: RenderPipeline,
}

fn layer_view(
    texture: &wgpu::Texture,
    format: wgpu::TextureFormat,
    layer: u32,
    mip: u32,
) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("stream.page"),
        format: Some(format),
        dimension: Some(wgpu::TextureViewDimension::D2),
        base_mip_level: mip,
        mip_level_count: Some(1),
        base_array_layer: layer,
        array_layer_count: Some(1),
        ..Default::default()
    })
}

pub fn copy_region(
    encoder: &mut wgpu::CommandEncoder,
    source: (&wgpu::Texture, u32, u32, [u32; 2]),
    dest: (&wgpu::Texture, u32, u32, [u32; 2]),
    size: [u32; 2],
) {
    let point = |texture, layer, mip, origin: [u32; 2]| wgpu::TexelCopyTextureInfo {
        texture,
        mip_level: mip,
        origin: wgpu::Origin3d {
            x: origin[0],
            y: origin[1],
            z: layer,
        },
        aspect: wgpu::TextureAspect::All,
    };
    encoder.copy_texture_to_texture(
        point(source.0, source.1, source.2, source.3),
        point(dest.0, dest.1, dest.2, dest.3),
        wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
    );
}

impl Finisher {
    pub fn new(gpu: &Gpu, geometry: PageGeometry, format: wgpu::TextureFormat) -> Self {
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("stream.finalize"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("stream.finalize"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
        let constants = constants(geometry);
        let module = shader::module(
            gpu,
            "stream.finalize",
            &[&constants, shader::FULLSCREEN, SOURCE],
        );
        let pipeline = |label, entry, target| {
            shader::fullscreen_pipeline(
                gpu,
                &shader::FullscreenPipeline {
                    label,
                    layout: &pipeline_layout,
                    module: &module,
                    fragment_entry: entry,
                    formats: &[target],
                    blend: None,
                },
            )
        };
        Self {
            fill: pipeline("stream.fill", "fill", RAW_FORMAT),
            down: pipeline("stream.down", "down", format),
            layout,
        }
    }

    pub fn scratch_group(&self, gpu: &Gpu, scratch: &wgpu::Texture) -> wgpu::BindGroup {
        let view = scratch.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("stream.scratch"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        })
    }

    fn draw(
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        pipeline: &RenderPipeline,
        group: &wgpu::BindGroup,
    ) -> Result<(), StillCompiling> {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stream.finalize"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline.get()?);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }

    pub fn fill(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        geometry: PageGeometry,
        pool: &wgpu::Texture,
        scratch: (&wgpu::Texture, &wgpu::BindGroup),
        page: u32,
    ) -> Result<(), StillCompiling> {
        copy_region(
            encoder,
            (pool, page, 0, [geometry.border; 2]),
            (scratch.0, 0, 0, [0, 0]),
            [geometry.tile_px; 2],
        );
        let target = layer_view(pool, RAW_FORMAT, page, 0);
        Self::draw(encoder, &target, &self.fill, scratch.1)
    }

    pub fn mips(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        pool: &wgpu::Texture,
        page: u32,
    ) -> Result<(), StillCompiling> {
        let format = pool.format();
        for mip in 1..pool.mip_level_count() {
            let source = layer_view(pool, format, page, mip - 1);
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("stream.down"),
                layout: &self.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source),
                }],
            });
            let target = layer_view(pool, format, page, mip);
            Self::draw(encoder, &target, &self.down, &group)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_take_the_neighbor_edge_next_to_the_shared_border() {
        let geometry = PageGeometry::new(900, 4, 3).unwrap();
        assert_eq!(
            strip(geometry, 0, -1, 0),
            Strip {
                source: [900, 4],
                dest: [0, 4],
                size: [4, 900]
            }
        );
        assert_eq!(
            strip(geometry, 0, 1, 1),
            Strip {
                source: [4, 4],
                dest: [904, 904],
                size: [4, 4]
            }
        );
        assert_eq!(
            strip(geometry, 2, 0, -1),
            Strip {
                source: [1, 225],
                dest: [1, 0],
                size: [225, 1]
            }
        );
    }

    #[test]
    fn finalize_shader_is_valid_wgsl() {
        let geometry = PageGeometry::new(900, 4, 3).unwrap();
        shader::check_wgsl(
            "stream.finalize",
            &[&constants(geometry), shader::FULLSCREEN, SOURCE],
        )
        .unwrap();
    }
}
