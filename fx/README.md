# zenith-fx

Particles by the million. They are simulated in compute shaders and never leave the graphics card, so their number is
limited by its memory and not by the processor.

![A spiral galaxy](../docs/media/galaxy.webp)

[The galaxy](../nebula/README.md) moves four million of them on every frame, and up to 16,777,216 fit.

## Use

A `ParticleSystem` needs a count, a time step and a shader that says where each particle belongs:

```rust file=nebula/src/lib.rs
let mut particles = ParticleSystem::new(
    gpu,
    &ParticleConfig {
        count: DEFAULT_COUNT,
        seed: DEFAULT_SEED,
        step: STEP_SECONDS,
        max_steps: MAX_STEPS,
        shapes: SHAPES_SOURCE,
        target_format: PARTICLE_FORMAT,
    },
)?;
```

Add a `SimulatePass`, then the passes that draw:

```rust file=nebula/src/lib.rs
graph.add_pass(SimulatePass::new("nebula.simulate", particles_of));
let passes = add_particle_passes(
    &mut graph,
    gpu,
    &particles,
    particles_of,
    ParticleTargets {
        sharp: ParticleTarget::Trails(accumulation),
        haze: &haze.map(ParticleTarget::Trails),
    },
    PassNames {
        splat: "nebula.splat",
        sprites: "nebula.sprites",
    },
)?;
```

On each frame call `ParticleSystem::advance` with the time that passed. The simulation moves in fixed steps, so it behaves the
same at every frame rate.

## Forces

Up to 16 act at once. Set `ParticleSystem::forces` whenever they change:

| `Force` | Does |
| --- | --- |
| `CurlNoise` | Swirls like smoke, without bunching up |
| `Point`, `Line` | Pull toward a place or a line, or push away |
| `Vortex` | Turns around an axis |
| `Drag` | Slows |
| `Shape` | Holds each particle to its place in a form |
| `Shock` | A shell that grows and pushes what it passes |

`ParticleSystem::kick` pushes once. `Morph` moves every particle from one form to another, each with its own delay and path.

## How it draws

- A particle that covers about a pixel is written straight into a buffer by a compute shader, which is far faster than
  drawing a triangle for it. Larger ones are drawn as sprites.
- Large soft particles go to layers at a half, a quarter and an eighth of the resolution. A cloud of gas costs a few
  thousand pixels instead of millions, and it looks the same.
- `ParticleTarget::Trails` keeps some of the last frame, for trails.
- A particle of negative size takes light away. That is how the galaxy gets its dark lanes of dust.
- Each particle takes 36 bytes. A count too large for one buffer is split over several.
