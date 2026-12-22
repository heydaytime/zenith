# Galaxy

Four million particles, simulated and drawn on every frame, that flow between four forms: a spiral galaxy, the shell of a
planetary nebula, a trefoil knot and a cloud of filaments. The scene is named `nebula`.

![A spiral galaxy](../docs/media/galaxy.webp)

```sh
cargo run --release -p zenith-view -- nebula --cmd count=4000000 --cmd orbit=0.75,0.62,8.5
```

[`fx`](../fx/README.md) simulates and draws the particles. This crate owns the forms (`shapes.wgsl`), the forces that move between them
(`director.rs`), the look (`look.rs`), the sky (`sky.rs`) and a scripted flight (`reel.rs`). The count goes up to 16,777,216.

## Picture

- **Sharp and haze layers.** A point-like star lands in the full-resolution layer; anything
  that covers several pixels, and every gas and dust particle, lands in one of three haze
  layers (half, quarter and eighth resolution) picked from its on-screen radius. The sky pass
  tent-upsamples the haze layers under the sharp layer, so near gas reads as soft volume and
  distant stars stay resolved points over a continuous glow.
- **Stretch, then grade.** The sky pass applies a colour-preserving asinh stretch, so the core
  keeps its colour instead of clipping to white. `PostStack` adds bloom and the finish
  (AgX, contrast, saturation, vignette, dither).
- **Dust absorbs.** Particles with a negative size subtract light, which draws the lanes
  along the galaxy's arms.

## Motion

- **Galaxy.** Stars orbit with a flat rotation curve and stream through a two-armed density
  wave that turns more slowly than they do, so the arms persist while the stars move through
  them. Gas, dust and HII knots ride the arms.
- **Cloud.** Filaments hold their shape under low curl turbulence.
- **Morph.** Each particle leaves on its own delay, ordered partly by its distance from the
  centre, and flies a curved path: swirled about the vertical axis and lifted outward at
  mid-flight.
- **Burst.** A spherical shock front expands from the centre, pushing particles outward in
  fingered lobes and heating them, with a brief flash at the core.

## Commands

| Command | Arguments | Effect |
|---|---|---|
| `count` | particles | Particle count, 1 to 16777216 |
| `shape` | 0 to 3 | Morph to galaxy, shell, knot or cloud (jump before the first frame) |
| `morph` | seconds | Morph duration |
| `cycle` | seconds | Hold time before morphing to the next form; 0 stops |
| `path` | swirl, lift, wave | Morph path: swirl radians, outward lift, centre-first order 0 to 1 |
| `stagger` | 0 to 4 | Spread of per-particle morph delays |
| `burst` | none or strength | Shock and flash; negative pulls inward |
| `fly` | yaw, pitch, distance, seconds, optional x, y, z | Eased camera flight to an orbit pose around a target |
| `view` | index, optional seconds | Fly to one of five preset views |
| `orbit` | yaw, pitch, distance | Set the orbit pose at once |
| `spin` | radians per second | Camera auto-rotation |
| `shot` | none or 0 to 4 | Play the scripted flight from a shot; no argument stops it |
| `pointer` | none or x, y, strength | Scripted pull along a screen ray |
| `trails` | 0 to 0.99 | Trail persistence |
| `smooth` | 0 to 0.95 | Temporal smoothing of the haze layers |
| `speed` | multiplier | Simulation speed |
| `turbulence` | multiplier | Curl noise strength |
| `seed`, `reset` | seed, none | Reseed the particles |
| `brightness`, `size`, `dust` | multiplier | Particle flux, sprite size, dust absorption |
| `exposure`, `bloom`, `stretch`, `saturation`, `contrast`, `stars` | value | Look |

Queries: `count`, `shape` (from, to, progress), `memory` (MiB), `time` (seconds, steps),
`pose` (yaw, pitch, distance) and `shot` (shot, progress within it, reel seconds, reel
length; shot is -1 when the reel is stopped).

## Scripted flight

`shot=i` resets the scene to the start of shot `i` (4M particles, seed 7, settled form,
exact camera pose, no trails or auto-rotation) and plays the reel from there to its end.
The reel is 40 seconds. Each row is the reel time at which the command runs.

| Time (s) | Command | Shot |
|---|---|---|
| 0.0 | `fly=0.75,0.4,13.5,8` | 0 establish: galaxy at 4M, slow push in from far |
| 8.0 | `fly=1.35,0.14,3.4,7.5,1.5,0,1.1` | 1 push: low, eased dive into the disc beside an arm |
| 16.0 | `fly=1.9,0.34,15,4` | 2 morph: pull back out |
| 16.0 | `morph=3.5` | |
| 16.5 | `shape=3` | galaxy becomes the cloud |
| 23.0 | `shape=0` | the cloud becomes the galaxy again |
| 28.0 | `trails=0.82` | 3 burst |
| 28.0 | `fly=2.3,0.46,17,6` | |
| 28.3 | `burst=1.2` | shock front and flash |
| 31.5 | `trails=0.6` | |
| 34.0 | `trails=0` | 4 pull-out |
| 34.0 | `fly=2.9,0.95,42,6` | rise and pull back to a wide view |

Shot starts: 0.0, 8.0, 16.0, 28.0 and 34.0 seconds. Capture the whole reel with
`?shot=nebula&frames=2400&cmd=shot:0`, or one shot with `cmd=shot:3`.
