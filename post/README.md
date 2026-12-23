# zenith-post

What a camera does to light, as passes: anti-aliasing, depth of field, occlusion, motion blur, exposure, bloom, colour and
grain. `PostStack` puts any of them in the right order.

![Pottery with depth of field, bloom and film colour](../docs/media/pottery-jars.webp)

Each effect is also a pass type to add on its own. Settings are read on every frame through a function of the scene's world
(`Getter<W, S>`, which is `fn(&W) -> S`), so changing them rebuilds nothing. No pass allocates while it runs.
`PostChain::add` is the short way to bloom and tone mapping alone.

## Usage

```rust file=pottery/src/lib.rs
PostStack::new(passes.output, |studio: &Studio| studio.finish)
    .depth(passes.targets.depth)
    .velocity(passes.targets.velocity)
    .taa(|_: &Studio| TaaSettings::default())
    .dof(|studio: &Studio| studio.dof)
    .bloom(zenith_post::DEFAULT_BLOOM_LEVELS)
    .add(&mut graph, init.gpu)?;
```

The stack also takes `ambient_occlusion`, `motion_blur`, `auto_exposure` and `sharpen`.

`depth` is the scene's single-sample reverse-Z depth at render resolution. Use
`DepthResolve::add` to get it from an MSAA depth buffer. TAA, depth of field, motion blur and
composite AO return `PostError::MissingDepth` without it. Each frame with TAA on, set
`camera.jitter_px = zenith_post::jitter(frame_index, render_scale)`.

Give `velocity` everything that writes depth: how far each surface moved across the picture since the last frame, the
camera's motion included and its jitter left out, as a share of the picture (`VELOCITY_FORMAT`). Zero means it stood still
in the picture, like a thing the camera carries. Only where nothing was drawn, at depth 0, is the camera's own motion used.

`PostStack::alpha` carries the scene's alpha to the output, for a canvas composited over a page. The scene
writes premultiplied colour with its coverage in alpha. TAA keeps alpha in its own `R16Float` history, clamped to
the neighbourhood like colour, and Finish reads it from there (`FinishAlpha::InTarget`). A pixel whose whole
3x3 neighbourhood is empty resolves to empty without reprojecting. Bloom adds light, and Finish raises alpha to the
brightest encoded channel, so every output colour stays within its alpha; the vignette, grain and dither touch
only what the scene covers. Ambient occlusion, depth of field, motion blur and sharpening return
`PostError::OpaqueEffect` with alpha.

## Chain order

| # | Stage | Pass types | Space and resolution |
|---|---|---|---|
| 0 | Ambient occlusion, lighting mode (outside the stack) | `Gtao` | Before the lit pass, at render resolution |
| 1 | Ambient occlusion, composite mode | `Gtao`, `AoComposite` | Linear HDR, render resolution |
| 2 | Temporal anti-aliasing and upscaling | `Taa` | Linear HDR, render to output resolution |
| 3 | Depth of field | `DepthOfField`, `StagePass` | Linear HDR, half-res gather |
| 4 | Motion blur | `MotionBlur` | Linear HDR, at the resolution TAA left |
| 5 | Auto exposure | `AutoExposure`, `ExposureResolve` | Linear HDR histogram, 1x1 storage result |
| 6 | Bloom | `Bloom` | Linear HDR mip chain |
| 7 | Finish | `Finish` | Chromatic aberration, bloom mix, exposure, vignette, white balance, lift/gamma/gain, saturation, curve, sRGB encode |
| 8 | Spatial upscale | `Easu` | Perceptual LDR, render to output resolution, only while the image is still at render resolution |
| 9 | Sharpen, grain, dither | `Rcas` | Perceptual LDR, output resolution |

Why this order:

- **AO first.** Occlusion darkens ambient light, so it belongs in lighting. In lighting
  mode the lit pass samples the `ao` target (`AO_FORMAT`, 1 = unoccluded) or upsamples the half-resolution one itself.
  Composite mode multiplies the whole lit image instead. That is a fallback for passes that
  cannot sample the target, and it runs before TAA so its half-res noise is filtered
  temporally too.
- **TAA before DOF, exposure and bloom.** TAA needs the raw, jittered scene: its
  neighborhood clamp only works on the scene's own edges, and its reprojection uses the
  scene depth. Blurring first would feed DOF's wide kernels into the history, which smears
  under motion and lets jitter crawl through the bokeh. In this order DOF and bloom gather
  from a stable, anti-aliased image, so highlights do not flicker frame to frame, and TAA
  also performs the temporal upscale, so later stages work at output resolution.
- **DOF, then motion blur, before bloom.** Out-of-focus and moving highlights should bloom
  as discs and streaks, not as sharp points blurred afterwards. Motion blur runs after TAA
  so it smears the resolved image and never enters the history.
- **Exposure after DOF.** The histogram sees the image as framed, and the result reaches
  Finish through a storage buffer with no CPU readback.
- **EASU and RCAS after tonemapping.** Both filters are designed for perceptual, display
  range values. Running them on HDR would ring around highlights.
- **Grain and dither last.** They must not be sharpened, upscaled or blurred, so RCAS
  applies them when it writes the output (or Finish does when no sharpening runs).

## Effects

**TAA** (`Taa`, `TaaSettings`):

- Halton(2,3) jitter. Its phase count grows as render scale falls (8 at native, 32 at 0.5).
- Reprojection from the closest depth in a 3x3 neighborhood: with the velocity target when given, otherwise with the
  camera's motion.
- `PostStack::surface_velocity` takes a `SURFACE_VELOCITY_FORMAT` target whose third channel names the surface in each
  pixel, 0 for none. At native resolution, a pixel whose whole 3x3 neighborhood is one surface takes its own sample
  instead of the reconstruction filter's. Use it for surfaces whose texture lookup cancels the jitter, such as print.
- Output is at output resolution, so render scale below 1 is temporal upscaling. Each output pixel weighs the 3x3
  rendered pixels around it by their distance: over one output pixel where the history is good, so detail finer than the
  render resolution builds up, and over one rendered pixel where it is not, so a fresh area is smooth. A frame whose
  samples all land far from an output pixel changes it little.
- Scenes that sample textures scale their gradients by `texture_footprint()`, or bias the mip level by its `log2`. It is
  the render scale while the camera is jittered and 1 otherwise. Without it a texture is read too blurred for TAA to
  restore.
- Catmull-Rom history fetch, held to a quarter beyond its darkest and brightest tap, so bright lights get no dark rings.
  A pixel that has not moved reads its own texel alone.
- Variance clipping on luminance and two colour differences of Reinhard-weighted samples. The box is half as wide again
  while a pixel stands still.
- A line thinner than a rendered pixel is missing from most frames, and clipping would erase it. Where the history
  leaves the box, four taps one rendered pixel to its sides tell a thin line, which is kept, from a trail, which is not.
- A confidence count drives the blend. It resets while the history is not valid (`Targets::history_valid`: the first
  frame after a rebuild that could not keep it), on off-screen history and on `reset()`, and is capped lower while the
  camera moves. It drops where the history moved differently from this pixel, which is what something uncovered or
  covered looks like. A render-scale change keeps the history.
- `history_frames` and `moving_history_frames` cap the confidence at rest and in motion. Higher is steadier and lags
  more. `variance_gamma` widens the clipping box: higher flickers less and trails more.
- Ping-pong `Rgba16Float` history at output resolution, colour in RGB, the confidence and the last motion packed in alpha.
  It is TAA's only output: `TaaOutput::color` is the current half of the pair, and the passes after TAA build their bind
  groups per parity (`ResizeCx::by_parity`) and read only its RGB.

**Depth of field** (`DepthOfField`, `DofSettings`):

- The circle of confusion comes from focus distance, f-stop and focal length (thin lens)
  and is clamped to `max_radius` × height, at most 32 px.
- Separate premultiplied near and far layers at half resolution.
- A max of the near circle of confusion over 16-texel half-res tiles, dilated 3x3, spreads foreground blur over
  the sharp background without haloing the background over the foreground.
- Hexagonal bokeh from two separable passes of dense 1-D sweeps along three axes, so bright
  HDR highlights become evenly lit hexagons. `aperture_rotation` turns the hexagon.

**GTAO** (`Gtao`, `AoInputs`, `AoSettings`, `AoComposite`):

- Horizon-based visibility at half resolution: slices × steps per side, with a world-space
  radius and falloff.
- Steps of 16 pixels or more read a quarter-size target of distances (`ao.far`), so a wide radius costs little more than a
  narrow one. Each texel holds one real pixel of its 4x4 block, never an average, so thin rails cast no halo.
- Normals come from depth (the shorter of each pair of neighbor differences), or from a given
  view-space normal target, tilted toward the eye where a bump would face away from it.
- A 4x4 Bayer rotation, cancelled exactly by a 5x5 tent denoise that rejects taps across
  depth edges. The tent is separable, so the denoise runs as two 5-tap passes (`ao.denoise_x`, `ao.denoise_y`);
  each rejects taps by their depth against the centre of its own line.
- A depth-aware bilinear upsample to an `R8Unorm` target at render resolution (`AoOutput::ao`).

`Gtao::add_half` leaves that last pass out, for a lit pass that upsamples as it shades, which costs less than a pass of its
own. `HalfAo::visibility` is the filtered occlusion at half resolution (`HALF_AO_FORMAT`): red is the visibility, 1 where
nothing occludes, and green is the distance along the view direction in world units. Its texel `t` holds pixel `2t`. Put
`AO_READ` after `shader::GLOBALS` in the lit shader and give it the texture and the fragment's own position:

```wgsl
@group(1) @binding(0) var half_ao: texture_2d<f32>;

@fragment
fn lit(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let visible = ambient_visibility(half_ao, position);
    return vec4f(ambient_light(position) * visible, 1.0);
}
```

The position's depth must be the one the prepass wrote, so a pass that draws without depth cannot use it.

**Auto exposure** (`AutoExposure`, `ExposureSettings`):

- A 128-bin log-luminance histogram (EV -14 to 8) with center weighting.
- The mean is taken between the `low_percent` and `high_percent` percentiles and clamped to
  `min_ev` to `max_ev`.
- Adaptation is exponential, with separate brightening and darkening speeds; `compensation`
  is in stops. It snaps on the first frame and on `reset()`, and keeps adapting across a resize or a
  render-scale change.
- `adapt_ev` and `exposure_for_ev` are the CPU references for the GPU code.

**Finish** (`Finish`, `FinishSettings`):

- White balance (temperature and tint through LMS).
- Lift, gamma and gain, plus contrast about 18% grey, and saturation.
- AgX or PBR Neutral curve.
- Radial chromatic aberration (1.0 is a subtle fringe) and vignette.
- Film grain: smooth value noise from a repeating 256x256 texture, shifted at random every frame and weighted toward
  midtones, added in display space so its strength is even across luminance.

**Motion blur** (`MotionBlur`, `MotionBlurSettings`):

- Per-pixel motion from the velocity target when given, otherwise from reprojecting depth
  with the previous view-projection (camera motion).
- Scaled by `shutter` (0.5 is a 180-degree shutter) and clamped to `max_blur` × height.
- `samples` taps along the motion with McGuire-style depth-aware weights, so a static
  background does not smear over a sharp foreground. Where both ends of a pixel's streak move as it does, as when the camera
  turns, the weights are those of one moving surface and no tap looks up its own motion. A still thing thinner than half
  that streak then smears.
- There is no tile-max dilation, so a fast object's blur stays inside its own silhouette
  against a background that is not moving.

**EASU and RCAS** (`Easu`, `Rcas`, `SharpenSettings`): an FSR1-style edge-adaptive 12-tap
upscale and robust contrast-adaptive sharpening, written from AMD's published description.
`PostStack::sharpen` adds EASU only when nothing before it upscaled (no TAA). With TAA, RCAS
is CAS-style sharpening at output resolution.

## Lab commands

All are off by default. `props=1` adds the test props: thin wires and rods, stairs and
creases, fairy lights, and a bright panel.

- Effects: `taa`, `msaa`, `dof`, `ao`, `ao_composite`, `exposure`, `upscale`, `motion_blur`.
- Motion blur: `shutter`.
- TAA: `taa_history`, `taa_gamma`.
- Depth of field: `dof_focus`, `dof_fstop`, `dof_focal`, `dof_rotation`, `dof_max`.
- Ambient occlusion: `ao_radius`, `ao_power`, `ao_quality=slices,steps`.
- Exposure: `exposure_comp`, `exposure_speed=up,down`, `exposure_range=min,max`, `ev`.
- Grading and lens: `wb=temperature,tint`, `lift`, `gamma`, `gain`, `contrast`, `saturation`,
  `ca`, `vignette`, `grain=intensity,size`, `bloom`.
- Sharpening and scale: `sharpen`, `scale`.
- Camera: `orbit=speed`, `pose=yaw,pitch,distance`, `sweep=period` (a bright-to-dark yaw
  sweep).
