use zenith_core::graph::{Pass, PassCx, PassError, PassIo};
use zenith_core::pipeline::ComputePipeline;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::{Gpu, shader, wgpu};

use crate::layouts::{entry, storage_texture_entry, texture_entry};
use crate::scene::{
    CUBE_FORMAT, DFG_SIZE, EnvironmentMaps, PbrScene, PbrWorld, SH_MIP_SIZE, layers_view,
};
use crate::shaders::{IBL_CONVERT, IBL_DFG, IBL_DOWNSAMPLE, IBL_PREFILTER, IBL_SH, ibl_parts};

const SLOT: u64 = 256;
const GROUP: u32 = 8;
const DFG_SAMPLES: u32 = 512;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct BakeParams {
    face_size: u32,
    mip: u32,
    samples: u32,
    source_size: u32,
    roughness: f32,
    source_mips: f32,
    pad: [f32; 2],
}

#[derive(Debug)]
struct Kernel {
    layout: wgpu::BindGroupLayout,
    pipeline: ComputePipeline,
}

impl Kernel {
    fn new(
        gpu: &Gpu,
        label: &str,
        source: &'static str,
        entry_point: &str,
        entries: &[wgpu::BindGroupLayoutEntry],
    ) -> Self {
        let layout = gpu
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            });
        let pipeline_layout = shader::pipeline_layout(gpu, label, &[&layout]);
        let module = shader::module(gpu, label, &ibl_parts(source));
        let pipeline = gpu.compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some(entry_point),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        Self { layout, pipeline }
    }

    fn group(&self, gpu: &Gpu, entries: &[wgpu::BindGroupEntry<'_>]) -> wgpu::BindGroup {
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pbr.ibl"),
            layout: &self.layout,
            entries,
        })
    }
}

fn params_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: wgpu::BufferSize::new(size_of::<BakeParams>() as u64),
        },
        count: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slots {
    prefilter_base: u32,
    sh: u32,
    dfg: u32,
}

impl Slots {
    fn new(maps: &EnvironmentMaps) -> Self {
        let prefilter_base = maps.radiance_mips;
        let sh = prefilter_base + maps.specular_mips() - 1;
        Self {
            prefilter_base,
            sh,
            dfg: sh + 1,
        }
    }

    fn offset(slot: u32) -> u32 {
        slot * SLOT as u32
    }
}

#[derive(Debug)]
pub struct IblPass {
    convert: Kernel,
    downsample: Kernel,
    prefilter: Kernel,
    sh: Kernel,
    dfg: Kernel,
    params: TrackedBuffer,
    slots: Slots,
    size: u32,
    downsample_groups: Vec<wgpu::BindGroup>,
    prefilter_groups: Vec<wgpu::BindGroup>,
    sh_group: wgpu::BindGroup,
    dfg_group: wgpu::BindGroup,
    convert_group: Option<(u64, wgpu::BindGroup)>,
    dfg_ready: bool,
    baked_revision: u64,
    baking_revision: u64,
    step: u32,
}

fn prefilter_samples(mip: u32) -> u32 {
    64 << (mip.saturating_sub(1)).min(2)
}

impl IblPass {
    pub fn new(gpu: &Gpu, scene: &PbrScene) -> Self {
        let maps = scene.environment_maps();
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let compute = wgpu::ShaderStages::COMPUTE;
        let array = wgpu::TextureViewDimension::D2Array;
        let convert = Kernel::new(
            gpu,
            "pbr.ibl.convert",
            IBL_CONVERT,
            "convert",
            &[
                texture_entry(
                    0,
                    compute,
                    wgpu::TextureSampleType::Uint,
                    wgpu::TextureViewDimension::D2,
                ),
                storage_texture_entry(1, CUBE_FORMAT, array),
                params_entry(2),
            ],
        );
        let downsample = Kernel::new(
            gpu,
            "pbr.ibl.downsample",
            IBL_DOWNSAMPLE,
            "downsample",
            &[
                texture_entry(0, compute, float, array),
                storage_texture_entry(1, CUBE_FORMAT, array),
                params_entry(2),
            ],
        );
        let prefilter = Kernel::new(
            gpu,
            "pbr.ibl.prefilter",
            IBL_PREFILTER,
            "prefilter",
            &[
                texture_entry(0, compute, float, wgpu::TextureViewDimension::Cube),
                storage_texture_entry(1, CUBE_FORMAT, array),
                params_entry(2),
            ],
        );
        let sh = Kernel::new(
            gpu,
            "pbr.ibl.sh",
            IBL_SH,
            "project",
            &[
                texture_entry(0, compute, float, array),
                shader::storage_entry(1, compute, false),
                params_entry(2),
            ],
        );
        let dfg = Kernel::new(
            gpu,
            "pbr.ibl.dfg",
            IBL_DFG,
            "integrate",
            &[
                storage_texture_entry(0, CUBE_FORMAT, wgpu::TextureViewDimension::D2),
                params_entry(1),
            ],
        );
        let slots = Slots::new(maps);
        let size = maps.size;
        let sh_mip = (size / SH_MIP_SIZE).trailing_zeros();
        let mut params = vec![0_u8; (u64::from(slots.dfg + 1) * SLOT) as usize];
        let mut write = |slot: u32, value: BakeParams| {
            let start = Slots::offset(slot) as usize;
            params[start..start + size_of::<BakeParams>()]
                .copy_from_slice(bytemuck::bytes_of(&value));
        };
        let source_mips = maps.radiance_mips as f32;
        for mip in 0..maps.radiance_mips {
            write(
                mip,
                BakeParams {
                    face_size: (size >> mip).max(1),
                    mip,
                    ..BakeParams::default()
                },
            );
        }
        for mip in 1..maps.specular_mips() {
            write(
                slots.prefilter_base + mip - 1,
                BakeParams {
                    face_size: size >> mip,
                    mip,
                    samples: prefilter_samples(mip),
                    source_size: size,
                    roughness: mip as f32 / (maps.specular_mips() - 1) as f32,
                    source_mips,
                    pad: [0.0; 2],
                },
            );
        }
        write(
            slots.sh,
            BakeParams {
                face_size: size >> sh_mip,
                mip: 0,
                ..BakeParams::default()
            },
        );
        write(
            slots.dfg,
            BakeParams {
                face_size: DFG_SIZE,
                samples: DFG_SAMPLES,
                ..BakeParams::default()
            },
        );
        let params = gpu.buffer_init(
            "pbr.ibl.params",
            &params,
            wgpu::BufferUsages::UNIFORM,
            MemoryCategory::Buffers,
        );
        let params_binding = |binding| {
            entry(
                binding,
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &params,
                    offset: 0,
                    size: wgpu::BufferSize::new(size_of::<BakeParams>() as u64),
                }),
            )
        };
        let downsample_groups = (1..maps.radiance_mips)
            .map(|mip| {
                let source = layers_view(&maps.radiance, mip - 1);
                let destination = layers_view(&maps.radiance, mip);
                downsample.group(
                    gpu,
                    &[
                        entry(0, wgpu::BindingResource::TextureView(&source)),
                        entry(1, wgpu::BindingResource::TextureView(&destination)),
                        params_binding(2),
                    ],
                )
            })
            .collect();
        let prefilter_groups = (1..maps.specular_mips())
            .map(|mip| {
                let destination = layers_view(&maps.specular, mip);
                prefilter.group(
                    gpu,
                    &[
                        entry(0, wgpu::BindingResource::TextureView(&maps.radiance_cube)),
                        entry(1, wgpu::BindingResource::TextureView(&destination)),
                        params_binding(2),
                    ],
                )
            })
            .collect();
        let sh_source = layers_view(&maps.radiance, sh_mip);
        let sh_group = sh.group(
            gpu,
            &[
                entry(0, wgpu::BindingResource::TextureView(&sh_source)),
                entry(1, maps.sh.as_entire_binding()),
                params_binding(2),
            ],
        );
        let dfg_group = dfg.group(
            gpu,
            &[
                entry(0, wgpu::BindingResource::TextureView(&maps.dfg_view)),
                params_binding(1),
            ],
        );
        Self {
            convert,
            downsample,
            prefilter,
            sh,
            dfg,
            params,
            slots,
            size,
            downsample_groups,
            prefilter_groups,
            sh_group,
            dfg_group,
            convert_group: None,
            dfg_ready: false,
            baked_revision: 0,
            baking_revision: 0,
            step: 0,
        }
    }

    pub fn baked_revision(&self) -> u64 {
        self.baked_revision
    }

    fn convert_group(&mut self, gpu: &Gpu, maps: &EnvironmentMaps) -> Option<&wgpu::BindGroup> {
        let source = maps.source()?;
        let revision = maps.revision();
        if self
            .convert_group
            .as_ref()
            .is_none_or(|(built, _)| *built != revision)
        {
            let destination = layers_view(&maps.radiance, 0);
            let group = self.convert.group(
                gpu,
                &[
                    entry(0, wgpu::BindingResource::TextureView(&source.view)),
                    entry(1, wgpu::BindingResource::TextureView(&destination)),
                    entry(
                        2,
                        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.params,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<BakeParams>() as u64),
                        }),
                    ),
                ],
            );
            self.convert_group = Some((revision, group));
        }
        self.convert_group.as_ref().map(|(_, group)| group)
    }

    fn record_base(
        &mut self,
        cx: &mut PassCx<'_>,
        maps: &EnvironmentMaps,
    ) -> Result<(), PassError> {
        let gpu = cx.gpu;
        let Some(convert_group) = self.convert_group(gpu, maps).cloned() else {
            return Err(cx.fail("the environment source vanished during its bake"));
        };
        let recorder = cx.encoder()?;
        {
            let mut pass = recorder.compute_pass("pbr.ibl.base");
            let groups = self.size.div_ceil(GROUP);
            pass.set_pipeline(self.convert.pipeline.get()?);
            pass.set_bind_group(1, &convert_group, &[0]);
            pass.dispatch_workgroups(groups, groups, 6);
            pass.set_pipeline(self.downsample.pipeline.get()?);
            for (index, group) in self.downsample_groups.iter().enumerate() {
                let mip = index as u32 + 1;
                let groups = (self.size >> mip).max(1).div_ceil(GROUP);
                pass.set_bind_group(1, group, &[Slots::offset(mip)]);
                pass.dispatch_workgroups(groups, groups, 6);
            }
        }
        recorder.raw().copy_texture_to_texture(
            maps.radiance.as_image_copy(),
            maps.specular.as_image_copy(),
            wgpu::Extent3d {
                width: self.size,
                height: self.size,
                depth_or_array_layers: 6,
            },
        );
        let mut pass = recorder.compute_pass("pbr.ibl.sh");
        pass.set_pipeline(self.sh.pipeline.get()?);
        pass.set_bind_group(1, &self.sh_group, &[Slots::offset(self.slots.sh)]);
        pass.dispatch_workgroups(1, 1, 1);
        Ok(())
    }

    fn record_prefilter(&self, cx: &mut PassCx<'_>, mip: u32) -> Result<(), PassError> {
        let recorder = cx.encoder()?;
        let mut pass = recorder.compute_pass("pbr.ibl.prefilter");
        let groups = (self.size >> mip).max(1).div_ceil(GROUP);
        pass.set_pipeline(self.prefilter.pipeline.get()?);
        pass.set_bind_group(
            1,
            &self.prefilter_groups[mip as usize - 1],
            &[Slots::offset(self.slots.prefilter_base + mip - 1)],
        );
        pass.dispatch_workgroups(groups, groups, 6);
        Ok(())
    }

    fn record_dfg(&mut self, cx: &mut PassCx<'_>) -> Result<(), PassError> {
        let recorder = cx.encoder()?;
        let mut pass = recorder.compute_pass("pbr.ibl.dfg");
        let groups = DFG_SIZE.div_ceil(GROUP);
        pass.set_pipeline(self.dfg.pipeline.get()?);
        pass.set_bind_group(1, &self.dfg_group, &[Slots::offset(self.slots.dfg)]);
        pass.dispatch_workgroups(groups, groups, 1);
        self.dfg_ready = true;
        Ok(())
    }
}

impl<W: PbrWorld> Pass<W> for IblPass {
    fn name(&self) -> &'static str {
        "pbr.ibl"
    }

    fn declare(&self, io: &mut PassIo) {
        io.encoder();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let maps = world.pbr().environment_maps();
        if !self.dfg_ready {
            self.record_dfg(cx)?;
        }
        let revision = maps.revision();
        if revision == self.baked_revision {
            return Ok(());
        }
        if revision != self.baking_revision {
            self.baking_revision = revision;
            self.step = 0;
        }
        if self.step == 0 {
            self.record_base(cx, maps)?;
        } else {
            self.record_prefilter(cx, self.step)?;
        }
        self.step += 1;
        if self.step == maps.specular_mips() {
            self.step = 0;
            self.baked_revision = revision;
        }
        Ok(())
    }
}
