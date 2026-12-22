use zenith_core::Gpu;
use zenith_core::graph::{
    ByParity, Graph, Pass, PassCx, PassError, PassHandle, PassIo, ResizeCx, TargetId,
};
use zenith_core::pipeline::ComputePipeline;
use zenith_core::shader;
use zenith_core::texture::memory::{MemoryCategory, TrackedBuffer};
use zenith_core::wgpu;

use crate::common::{self, Bind, COMPUTE, Getter};

const SOURCE: &str = include_str!("exposure.wgsl");
const BINS: u64 = 128;
const STATE_BYTES: u64 = 16;
const WORKGROUP: u32 = 16;
const HISTOGRAM_MIN_LOG: f32 = -14.0;
const HISTOGRAM_RANGE: f32 = 22.0;

pub(crate) const EXPOSURE_READ: &str = "struct ExposureState { exposure: f32, ev: f32, target_ev: f32, valid: f32, }\n@group(1) @binding(3) var<storage, read> exposure_state: ExposureState;\nfn auto_exposure() -> f32 { return exposure_state.exposure; }";
pub(crate) const NO_EXPOSURE: &str = "fn auto_exposure() -> f32 { return 1.0; }";

pub(crate) fn shader_parts() -> [&'static str; 3] {
    [shader::GLOBALS, shader::COLOR, SOURCE]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExposureSettings {
    pub compensation: f32,
    pub min_ev: f32,
    pub max_ev: f32,
    pub speed_brighten: f32,
    pub speed_darken: f32,
    pub low_percent: f32,
    pub high_percent: f32,
    pub center_weight: f32,
}

impl Default for ExposureSettings {
    fn default() -> Self {
        Self {
            compensation: 0.0,
            min_ev: -10.0,
            max_ev: 6.0,
            speed_brighten: 3.0,
            speed_darken: 1.0,
            low_percent: 0.5,
            high_percent: 0.95,
            center_weight: 0.5,
        }
    }
}

pub fn adapt_ev(current: f32, target: f32, dt: f32, settings: &ExposureSettings) -> f32 {
    let speed = if target > current {
        settings.speed_brighten
    } else {
        settings.speed_darken
    };
    current + (target - current) * (1.0 - (-dt * speed).exp())
}

pub fn exposure_for_ev(ev: f32, settings: &ExposureSettings) -> f32 {
    0.18 * (settings.compensation - ev).exp2()
}

#[derive(Clone, Debug)]
pub struct ExposureBuffer {
    buffer: wgpu::Buffer,
}

impl ExposureBuffer {
    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    min_log: f32,
    log_range: f32,
    low_percent: f32,
    high_percent: f32,
    min_ev: f32,
    max_ev: f32,
    compensation: f32,
    speed_brighten: f32,
    speed_darken: f32,
    center_weight: f32,
    reset: f32,
    stride: u32,
}

#[derive(Debug)]
pub struct ExposureOutput<W> {
    pub histogram: PassHandle<AutoExposure<W>>,
    pub resolve: PassHandle<ExposureResolve>,
    pub exposure: ExposureBuffer,
}

#[derive(Debug)]
pub struct AutoExposure<W> {
    settings: Getter<W, ExposureSettings>,
    input: TargetId,
    histogram: TrackedBuffer,
    state: TrackedBuffer,
    params: TrackedBuffer,
    layout: wgpu::BindGroupLayout,
    pipeline: ComputePipeline,
    group: Option<ByParity<wgpu::BindGroup>>,
    dispatch: (u32, u32),
    stride: u32,
    reset: bool,
}

#[derive(Debug)]
pub struct ExposureResolve {
    pipeline: ComputePipeline,
    group: wgpu::BindGroup,
}

impl<W: 'static> AutoExposure<W> {
    pub fn add(
        graph: &mut Graph<W>,
        gpu: &Gpu,
        input: TargetId,
        settings: Getter<W, ExposureSettings>,
    ) -> ExposureOutput<W> {
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let histogram = gpu.buffer(
            "exposure.histogram",
            BINS * 4,
            storage,
            MemoryCategory::Buffers,
        );
        let state = gpu.buffer(
            "exposure.state",
            STATE_BYTES,
            storage,
            MemoryCategory::Buffers,
        );
        let params = common::uniform::<Params>(gpu, "exposure.params");
        let buffers = [
            shader::storage_entry(0, COMPUTE, false),
            shader::storage_entry(1, COMPUTE, false),
            common::uniform_entry(2, COMPUTE),
        ];
        let resolve_layout = common::layout(gpu, "exposure.resolve", &buffers);
        let mut entries = buffers.to_vec();
        entries.push(common::texture_entry(3, COMPUTE));
        let layout = common::layout(gpu, "exposure.histogram", &entries);
        let module = common::module(gpu, "exposure", &shader_parts());
        let pipeline = common::compute(
            gpu,
            "exposure.histogram",
            &shader::pipeline_layout(gpu, "exposure.histogram", &[&layout]),
            &module,
            "build",
        );
        let resolve_pipeline = common::compute(
            gpu,
            "exposure.resolve",
            &shader::pipeline_layout(gpu, "exposure.resolve", &[&resolve_layout]),
            &module,
            "resolve",
        );
        let resolve_group = common::group(
            gpu,
            "exposure.resolve",
            &resolve_layout,
            &[
                Bind::Buffer(&histogram),
                Bind::Buffer(&state),
                Bind::Buffer(&params),
            ],
        );
        let exposure = ExposureBuffer {
            buffer: (*state).clone(),
        };
        let histogram = graph.add_pass(Self {
            settings,
            input,
            histogram,
            state,
            params,
            layout,
            pipeline,
            group: None,
            dispatch: (1, 1),
            stride: 2,
            reset: true,
        });
        let resolve = graph.add_pass(ExposureResolve {
            pipeline: resolve_pipeline,
            group: resolve_group,
        });
        ExposureOutput {
            histogram,
            resolve,
            exposure,
        }
    }

    pub fn reset(&mut self) {
        self.reset = true;
    }
}

impl<W: 'static> Pass<W> for AutoExposure<W> {
    fn name(&self) -> &'static str {
        "exposure.histogram"
    }

    fn declare(&self, io: &mut PassIo) {
        io.compute().sample(self.input);
    }

    fn resize(&mut self, cx: &ResizeCx<'_>) -> Result<(), PassError> {
        let extent = cx.targets.extent(self.input);
        self.stride = if extent.y > 1200 { 4 } else { 2 };
        let cells = |length: u32| length.div_ceil(self.stride).div_ceil(WORKGROUP);
        self.dispatch = (cells(extent.x), cells(extent.y));
        let group = cx.by_parity(|targets| {
            Ok(common::group(
                cx.gpu,
                "exposure.histogram",
                &self.layout,
                &[
                    Bind::Buffer(&self.histogram),
                    Bind::Buffer(&self.state),
                    Bind::Buffer(&self.params),
                    Bind::View(targets.view(self.input)),
                ],
            ))
        })?;
        self.group = Some(group);
        Ok(())
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let settings = (self.settings)(world);
        let reset = self.reset;
        self.reset = false;
        let params = Params {
            min_log: HISTOGRAM_MIN_LOG,
            log_range: HISTOGRAM_RANGE,
            low_percent: settings.low_percent.clamp(0.0, 1.0),
            high_percent: settings.high_percent.clamp(0.0, 1.0),
            min_ev: settings.min_ev,
            max_ev: settings.max_ev.max(settings.min_ev),
            compensation: settings.compensation,
            speed_brighten: settings.speed_brighten.max(0.0),
            speed_darken: settings.speed_darken.max(0.0),
            center_weight: settings.center_weight.clamp(0.0, 1.0),
            reset: if reset { 1.0 } else { 0.0 },
            stride: self.stride,
        };
        common::write(cx.gpu, &self.params, &params);
        let Some(group) = &self.group else {
            return Err(cx.fail("executed before resize built its bind group"));
        };
        let group = group.get(cx.targets);
        let pass = cx.compute()?;
        pass.set_pipeline(self.pipeline.get()?);
        pass.set_bind_group(1, group, &[]);
        pass.dispatch_workgroups(self.dispatch.0, self.dispatch.1, 1);
        Ok(())
    }
}

impl<W> Pass<W> for ExposureResolve {
    fn name(&self) -> &'static str {
        "exposure.resolve"
    }

    fn declare(&self, io: &mut PassIo) {
        io.compute();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &W) -> Result<(), PassError> {
        let pass = cx.compute()?;
        pass.set_pipeline(self.pipeline.get()?);
        pass.set_bind_group(1, &self.group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptation_moves_toward_the_target_at_the_direction_speed() {
        let settings = ExposureSettings::default();
        let brighter = adapt_ev(0.0, 4.0, 0.1, &settings);
        let darker = adapt_ev(0.0, -4.0, 0.1, &settings);
        assert!(brighter > 0.0 && brighter < 4.0);
        assert!(darker < 0.0 && darker > -4.0);
        assert!(brighter.abs() > darker.abs());
        let expected = 4.0 * (1.0 - (-0.3_f32).exp());
        assert!((brighter - expected).abs() < 1e-5);
    }

    #[test]
    fn adaptation_converges_and_never_overshoots() {
        let settings = ExposureSettings::default();
        let mut ev = -6.0;
        for _ in 0..600 {
            let next = adapt_ev(ev, 2.0, 1.0 / 60.0, &settings);
            assert!(next >= ev && next <= 2.0);
            ev = next;
        }
        assert!((ev - 2.0).abs() < 1e-3);
    }

    #[test]
    fn zero_time_step_holds_the_exposure() {
        let settings = ExposureSettings::default();
        assert!((adapt_ev(1.5, -3.0, 0.0, &settings) - 1.5).abs() < f32::EPSILON);
    }

    #[test]
    fn compensation_scales_exposure_by_stops() {
        let base = ExposureSettings::default();
        let plus_one = ExposureSettings {
            compensation: 1.0,
            ..base
        };
        let ratio = exposure_for_ev(-2.0, &plus_one) / exposure_for_ev(-2.0, &base);
        assert!((ratio - 2.0).abs() < 1e-5);
        assert!((exposure_for_ev(0.0, &base) - 0.18).abs() < 1e-6);
    }
}
