mod clock;
mod error;
mod forces;
mod layout;
mod passes;
mod pipelines;
mod ramp;
pub mod shaders;
mod system;
mod uniforms;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

pub use clock::StepClock;
pub use error::FxError;
pub use forces::{Force, ForceRecord, ForceSet, Impulse, MAX_FORCES};
pub use layout::{
    ARRAY_STRIDE, MAX_PARTICLES, PageSpan, ParticleLayout, VERTICES_PER_PARTICLE, WORKGROUP_SIZE,
};
pub use passes::{
    ParticlePasses, ParticleTarget, ParticleTargets, PassNames, Select, SimulatePass, SplatPass,
    SpritePass, add_particle_passes,
};
pub use ramp::{ColorRamp, MAX_STOPS};
pub use system::{Page, ParticleConfig, ParticleSystem};
pub use uniforms::{Dynamics, MAX_SPLAT_LEVELS, Morph, SPLAT_FIXED_SCALE, SpriteSettings};
