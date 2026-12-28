# zenith-core

The part every scene stands on: the GPU, the render graph, cameras, input, assets, meshes, pipelines, timing and
[quality](../docs/quality.md). [How it works](../docs/how-it-works.md) tells the story; this page is the reference.

## The GPU

`Gpu::request` opens the adapter with every `OptionalFeature` it offers and its full limits.

- `Gpu::check` returns the first fault: a lost device or an error nothing else caught. The graph calls it on every frame.
- `Gpu::hdr_format` is `Rg11b10Ufloat` where the card can draw, filter and blend it, and `Rgba16Float` elsewhere.
  `Gpu::msaa_hdr_format` also needs 4x multisampling.
- `Gpu::memoryless_attachments` is true when a target can live only inside the GPU: Metal's memoryless storage, Vulkan's
  lazily allocated memory. WebGPU does not report it, so the browser engine answers for it.
- `Gpu::buffer`, `Gpu::uniform_buffer`, `Gpu::buffer_init` and `Gpu::texture` count their bytes in a `MemoryTracker` and give
  them back when dropped. `zenith-shot` prints the totals.

## The graph

`Graph<World>` holds the passes and the targets they share. `World` is whatever the scene wants its passes to read.

| Declare | With |
| --- | --- |
| A target for this frame | `Graph::transient` |
| A target that remembers the last frame | `Graph::history`, which gives a `current` and a `previous` |
| A pass | `Graph::add_pass`, which returns a handle for `Graph::pass_mut` |

A target's size is a share of the render size, a share of the output size, or fixed.

A pass has four methods:

| Method | Called | For |
| --- | --- | --- |
| `name` | | Timings and errors |
| `declare` | When the graph is planned | What it reads and writes, through `PassIo` |
| `resize` | When its targets are made again | Bindings that hold a target |
| `execute` | On every frame | Uploading uniforms and drawing |

There are three kinds. For `PassKind::Raster` the graph opens the render pass, for `PassKind::Compute` the compute pass, and
in `PassKind::Encoder` the pass opens its own through `EncoderRecorder`. Bind group 0 is always
`globals::FrameGlobals`: the camera, the time, the size and four samplers. For an explicit mip level use `linear_clamp` or `linear_repeat`.
Use `anisotropic_clamp` for sloping surfaces with an implicit footprint or explicit gradients, and `nearest_clamp`
for the closest texel.

The plan:

- Targets with the same description and lifetimes that do not overlap share a texture.
- Whether a target is stored or discarded follows from what reads it later.
- A target one pass clears and discards takes no memory where the card allows it.
- A target past the device's limit fails with `GraphError::TargetTooLarge`.
- A history target's two textures swap on every frame. In `Pass::resize`, `ResizeCx::view` and `ResizeCx::mip_view` refuse a
  history target. Build both cases with `ResizeCx::by_parity`, and take the current one with `ByParity::get`.
- A rebuild keeps every target whose description is unchanged and frees the memory of the rest at once. Anti-aliasing
  survives a change of render scale this way. `Targets::history_valid` says whether a history target holds the last frame.
- `Graph::release_targets` shrinks an idle graph's targets to one pixel and keeps its pipelines.

## Pipelines

Request every pipeline from `Gpu::render_pipeline` or `Gpu::compute_pipeline`, and bind it with `pipeline.get()?`.

On the desktop the request compiles it. In a browser it returns at once and the browser compiles on its own threads;
the ordinary call would hold up everything else on the page that draws. At most half the machine's threads compile
at a time, because Chrome compiles its own drawing shaders on the same ones.

`Gpu::compiling` counts what is left. Binding a pipeline too early fails with `StillCompiling`, which names it.

## Shaders

`shader::module` joins named pieces of WGSL with a scene's own: `GLOBALS`, `FULLSCREEN`, `COLOR` and `MATH`.
`texture_footprint()` in `GLOBALS` says how much to shrink a texture's gradients so that anti-aliasing can restore full detail
below render scale 1.
`shader::fullscreen_pipeline` and `shader::mesh_pipeline` build the usual pipelines. `shader::check_wgsl` validates a
composition in a test, with no graphics card.

## The camera

Depth is reversed with the far plane at infinity: 0 is far away, and precision is even at every distance. Use `DEPTH_FORMAT`,
`DEPTH_CLEAR` and `DEPTH_COMPARE`.

- `OrbitController` turns drag, wheel and pinch into a pose, with inertia, limits and eased flights.
- `CameraHistory` keeps the last frame's view, which motion vectors and anti-aliasing need.
- `Lens::Shifted` moves the optical axis off centre, for a scene that shares one view with the page around it.

## Assets

`AssetServer` loads once however often a path is asked for, shows a fallback until it lands, and makes the smaller
copies a texture needs. It reads files through `FileAssets` on the desktop and URLs through `WebAssets` in a page.

- `AssetServer::release_texture` frees one. `AssetServer::begin_scope` and `AssetServer::release_before` free everything a scene
  loaded. A handle that was released reports `AssetError::Released` and never shows another texture.
- `AssetServer::rewrite_texture` repaints a texture in place.
- `WebAssets` decodes in a worker and uploads at most 4.5 million pixels per frame. Streamed tiles wait for a scene's first
  picture.

## Timing

`FrameStats` keeps percentiles of the frame interval, the CPU time, the GPU time and the time of each pass. GPU
timestamps come back a few frames later through a ring of three slots, so nothing waits for them. Each pass is charged
from the end of the one before it, because passes overlap on tile-based GPUs.
