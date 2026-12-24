use zenith_core::graph::{Graph, PassError, PassHandle, TargetDesc, TargetId};
use zenith_core::{Gpu, ZenithError};

use crate::ao::{AoComposite, AoInputs, AoSettings, Gtao};
use crate::bloom::{Bloom, BloomOutput};
use crate::common::{Getter, LDR_FORMAT, Resolution};
use crate::dof::{DepthOfField, DofInputs, DofOutput, DofSettings};
use crate::exposure::{AutoExposure, ExposureOutput, ExposureSettings};
use crate::finish::{Finish, FinishAlpha, FinishInputs, FinishSettings, FinishTarget};
use crate::motion_blur::{MotionBlur, MotionBlurInputs, MotionBlurOutput, MotionBlurSettings};
use crate::taa::{Taa, TaaInputs, TaaOutput, TaaSettings, Velocity};
use crate::upscale::{Easu, Rcas, SharpenSettings};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PostError {
    MissingDepth { effect: &'static str },
    OpaqueEffect { effect: &'static str },
}

impl std::fmt::Display for PostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingDepth { effect } => write!(
                f,
                "{effect} needs the scene depth: pass it with PostStack::depth"
            ),
            Self::OpaqueEffect { effect } => {
                write!(f, "{effect} drops alpha: build PostStack::alpha without it")
            }
        }
    }
}

impl std::error::Error for PostError {}

impl From<PostError> for ZenithError {
    fn from(error: PostError) -> Self {
        Self::Pass(PassError::Failed {
            pass: "zenith-post",
            message: error.to_string(),
        })
    }
}

type Add<W, I, S, O> = fn(&mut Graph<W>, &Gpu, I, Getter<W, S>) -> O;

#[derive(Debug)]
struct Effect<W, I, S, O> {
    settings: Getter<W, S>,
    add: Add<W, I, S, O>,
}

impl<W, I, S, O> Clone for Effect<W, I, S, O> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<W, I, S, O> Copy for Effect<W, I, S, O> {}

impl<W, I, S, O> Effect<W, I, S, O> {
    fn add(self, graph: &mut Graph<W>, gpu: &Gpu, inputs: I) -> O {
        (self.add)(graph, gpu, inputs, self.settings)
    }
}

type AoEffect<W> = Effect<W, (TargetId, AoInputs), AoSettings, (TargetId, PassHandle<Gtao<W>>)>;
type SharpenEffect<W> =
    Effect<W, SharpenInputs<W>, SharpenSettings, (Option<TargetId>, PassHandle<Rcas<W>>)>;

#[derive(Debug)]
struct SharpenInputs<W> {
    ldr: TargetId,
    upscale: bool,
    finish: Getter<W, FinishSettings>,
}

fn add_ambient_occlusion<W: 'static>(
    graph: &mut Graph<W>,
    gpu: &Gpu,
    (color, inputs): (TargetId, AoInputs),
    settings: Getter<W, AoSettings>,
) -> (TargetId, PassHandle<Gtao<W>>) {
    let half = Gtao::add_half(graph, gpu, inputs, settings);
    let pass = half.pass;
    (AoComposite::add(graph, gpu, color, half), pass)
}

fn add_sharpen<W: 'static>(
    graph: &mut Graph<W>,
    gpu: &Gpu,
    SharpenInputs {
        ldr,
        upscale,
        finish,
    }: SharpenInputs<W>,
    settings: Getter<W, SharpenSettings>,
) -> (Option<TargetId>, PassHandle<Rcas<W>>) {
    let easu = upscale.then(|| Easu::add(graph, gpu, ldr));
    let rcas = Rcas::add(graph, gpu, easu.unwrap_or(ldr), settings, finish);
    (easu, rcas)
}

#[derive(Debug)]
pub struct PostStack<W> {
    color: TargetId,
    resolution: Resolution,
    depth: Option<TargetId>,
    velocity: Option<Velocity>,
    normals: Option<TargetId>,
    ao: Option<AoEffect<W>>,
    taa: Option<Getter<W, TaaSettings>>,
    dof: Option<Effect<W, DofInputs, DofSettings, DofOutput<W>>>,
    motion_blur: Option<Effect<W, MotionBlurInputs, MotionBlurSettings, MotionBlurOutput<W>>>,
    exposure: Option<Effect<W, TargetId, ExposureSettings, ExposureOutput<W>>>,
    bloom_levels: Option<u32>,
    sharpen: Option<SharpenEffect<W>>,
    finish: Getter<W, FinishSettings>,
    alpha: bool,
}

#[derive(Debug)]
pub struct PostPasses<W> {
    pub ao: Option<PassHandle<Gtao<W>>>,
    pub taa: Option<TaaOutput<W>>,
    pub dof: Option<DofOutput<W>>,
    pub motion_blur: Option<MotionBlurOutput<W>>,
    pub exposure: Option<ExposureOutput<W>>,
    pub bloom: Option<BloomOutput>,
    pub finish: PassHandle<Finish<W>>,
    pub easu: Option<TargetId>,
    pub rcas: Option<PassHandle<Rcas<W>>>,
}

impl<W: 'static> PostStack<W> {
    pub fn new(color: TargetId, finish: Getter<W, FinishSettings>) -> Self {
        Self {
            color,
            resolution: Resolution::Render,
            depth: None,
            velocity: None,
            normals: None,
            ao: None,
            taa: None,
            dof: None,
            motion_blur: None,
            exposure: None,
            bloom_levels: None,
            sharpen: None,
            finish,
            alpha: false,
        }
    }

    #[must_use]
    pub fn alpha(self) -> Self {
        Self {
            alpha: true,
            ..self
        }
    }

    #[must_use]
    pub fn upscaled(self) -> Self {
        Self {
            resolution: Resolution::Output,
            ..self
        }
    }

    #[must_use]
    pub fn depth(self, depth: TargetId) -> Self {
        Self {
            depth: Some(depth),
            ..self
        }
    }

    #[must_use]
    pub fn velocity(self, velocity: TargetId) -> Self {
        Self {
            velocity: Some(Velocity {
                target: velocity,
                surfaces: false,
            }),
            ..self
        }
    }

    #[must_use]
    pub fn surface_velocity(self, velocity: TargetId) -> Self {
        Self {
            velocity: Some(Velocity {
                target: velocity,
                surfaces: true,
            }),
            ..self
        }
    }

    #[must_use]
    pub fn normals(self, normals: TargetId) -> Self {
        Self {
            normals: Some(normals),
            ..self
        }
    }

    #[must_use]
    pub fn ambient_occlusion(self, settings: Getter<W, AoSettings>) -> Self {
        Self {
            ao: Some(Effect {
                settings,
                add: add_ambient_occlusion,
            }),
            ..self
        }
    }

    #[must_use]
    pub fn taa(self, settings: Getter<W, TaaSettings>) -> Self {
        Self {
            taa: Some(settings),
            ..self
        }
    }

    #[must_use]
    pub fn dof(self, settings: Getter<W, DofSettings>) -> Self {
        Self {
            dof: Some(Effect {
                settings,
                add: DepthOfField::add,
            }),
            ..self
        }
    }

    #[must_use]
    pub fn motion_blur(self, settings: Getter<W, MotionBlurSettings>) -> Self {
        Self {
            motion_blur: Some(Effect {
                settings,
                add: MotionBlur::add,
            }),
            ..self
        }
    }

    #[must_use]
    pub fn auto_exposure(self, settings: Getter<W, ExposureSettings>) -> Self {
        Self {
            exposure: Some(Effect {
                settings,
                add: AutoExposure::add,
            }),
            ..self
        }
    }

    #[must_use]
    pub fn bloom(self, levels: u32) -> Self {
        Self {
            bloom_levels: Some(levels),
            ..self
        }
    }

    #[must_use]
    pub fn sharpen(self, settings: Getter<W, SharpenSettings>) -> Self {
        Self {
            sharpen: Some(Effect {
                settings,
                add: add_sharpen,
            }),
            ..self
        }
    }

    fn require_depth(&self, effect: &'static str) -> Result<TargetId, PostError> {
        self.depth.ok_or(PostError::MissingDepth { effect })
    }

    fn check_alpha(&self) -> Result<(), PostError> {
        let opaque = [
            ("ambient occlusion", self.ao.is_some()),
            ("depth of field", self.dof.is_some()),
            ("motion blur", self.motion_blur.is_some()),
            ("sharpening", self.sharpen.is_some()),
        ];
        match opaque.into_iter().find(|(_, used)| self.alpha && *used) {
            Some((effect, _)) => Err(PostError::OpaqueEffect { effect }),
            None => Ok(()),
        }
    }

    pub fn add(self, graph: &mut Graph<W>, gpu: &Gpu) -> Result<PostPasses<W>, PostError> {
        self.check_alpha()?;
        let mut color = self.color;
        let mut alpha = if self.alpha {
            FinishAlpha::InColor
        } else {
            FinishAlpha::Opaque
        };
        let mut resolution = self.resolution;
        let ao = match self.ao {
            Some(effect) => {
                let inputs = AoInputs {
                    depth: self.require_depth("ambient occlusion")?,
                    normals: self.normals,
                };
                let (composited, pass) = effect.add(graph, gpu, (color, inputs));
                color = composited;
                Some(pass)
            }
            None => None,
        };
        let taa = match self.taa {
            Some(settings) => {
                let output = Taa::add(
                    graph,
                    gpu,
                    TaaInputs {
                        color,
                        depth: self.require_depth("temporal anti-aliasing")?,
                        velocity: self.velocity,
                        alpha: self.alpha,
                    },
                    settings,
                );
                color = output.color;
                if let Some(target) = output.alpha {
                    alpha = FinishAlpha::InTarget(target);
                }
                resolution = Resolution::Output;
                Some(output)
            }
            None => None,
        };
        let dof = match self.dof {
            Some(effect) => {
                let output = effect.add(
                    graph,
                    gpu,
                    DofInputs {
                        color,
                        depth: self.require_depth("depth of field")?,
                        resolution,
                    },
                );
                color = output.color;
                Some(output)
            }
            None => None,
        };
        let motion_blur = match self.motion_blur {
            Some(effect) => {
                let inputs = MotionBlurInputs {
                    color,
                    depth: self.require_depth("motion blur")?,
                    velocity: self.velocity.map(|velocity| velocity.target),
                    resolution,
                };
                let output = effect.add(graph, gpu, inputs);
                color = output.color;
                Some(output)
            }
            None => None,
        };
        let exposure = self.exposure.map(|effect| effect.add(graph, gpu, color));
        let bloom = self
            .bloom_levels
            .map(|levels| Bloom::add(graph, gpu, color, levels));
        let ldr = self.sharpen.map(|_| {
            graph.transient(TargetDesc::new(
                "finish.ldr",
                LDR_FORMAT,
                resolution.size(1.0),
            ))
        });
        let finish = Finish::add(
            graph,
            gpu,
            FinishInputs {
                color,
                bloom: bloom.map(|bloom| bloom.chain),
                target: ldr.map_or(FinishTarget::Output, FinishTarget::Ldr),
                alpha,
            },
            exposure.as_ref().map(|exposure| &exposure.exposure),
            self.finish,
        );
        let (easu, rcas) = match (self.sharpen, ldr) {
            (Some(effect), Some(ldr)) => {
                let inputs = SharpenInputs {
                    ldr,
                    upscale: resolution == Resolution::Render,
                    finish: self.finish,
                };
                let (easu, rcas) = effect.add(graph, gpu, inputs);
                (easu, Some(rcas))
            }
            _ => (None, None),
        };
        Ok(PostPasses {
            ao,
            taa,
            dof,
            motion_blur,
            exposure,
            bloom,
            finish,
            easu,
            rcas,
        })
    }
}
