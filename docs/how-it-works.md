# How it works

A scene describes its frame as a list of passes and the textures they read and write. Zenith plans that list once, then
replays it with nothing left to decide. This page follows one frame through the engine, using the
[pottery](../pottery/README.md) as the example.

![Pottery on a table in window light](media/pottery.webp)

## One frame

```mermaid
flowchart LR
  input[Input, time] --> update["Scene::update<br/>moves the world"]
  update --> render["Scene::render<br/>Graph::render"]
  render --> plan{"Size, format or<br/>passes changed?"}
  plan -- yes --> rebuild[Plan targets, resize passes] --> record
  plan -- no --> record[Record every pass] --> submit[Submit] --> show[Show or read back]
```

1. The host calls `Scene::update` with the time, the input, the assets and the size of the output. The host is a window, a
   browser tab or the [headless renderer](../headless/README.md); a scene cannot tell which.
2. The host calls `Scene::render` with the texture to draw on and a render scale.
3. The scene hands its world to `Graph::render`, which checks for GPU faults, collects the last finished timings, records
   every pass into one command buffer and submits it.
4. The host shows the frame.

## The graph

A pass names what it touches before it draws anything:

```rust file=pool/src/lib.rs
fn declare(&self, io: &mut PassIo) {
    let clear = ColorLoad::Clear(wgpu::Color::BLACK);
    match self.write {
        Some(target) => io.color(target, clear),
        None => io.output(clear),
    }
    .sample(self.read);
}
```

From these declarations the graph works out what would otherwise be done by hand, and done wrong:

- **Which textures can share memory.** Two targets that never live at the same time get one texture.
- **What to keep.** A target nothing reads later is never written back to memory, which matters most on phones and laptops.
- **What needs no memory at all.** On hardware that offers it, a depth buffer one pass clears and discards lives only inside
  the GPU.
- **What is wrong.** A read before any write, a cycle or a target larger than the device allows fails with the pass's name.

This is the pottery's graph. The arrows are textures:

```mermaid
flowchart LR
  shadows[Shadow maps] --> forward
  prepass[Depth, normals, motion] --> ao[Occlusion] --> forward[Lit scene]
  prepass --> forward
  room[Room light, baked once] --> forward
  forward --> taa[Anti-aliasing] --> dof[Depth of field] --> bloom[Bloom] --> finish[Colour] --> output[Output]
  prepass --> taa
```

### Memory of the last frame

Water, trails and anti-aliasing need the frame before this one. `Graph::history` declares such a target: two textures that swap
roles on every frame. A pass that would need a different texture each frame builds both cases once, with
`ResizeCx::by_parity`, and picks the right one as it draws. Asking for just one of the two is an error, so the
usual one-frame-late bug cannot be written.

## Why it is fast

**Work is done once.** Pipelines, bindings and buffers are made when a scene starts or its size changes. During a frame
the engine writes a few uniforms and records commands. It makes no heap allocation, and
[a test](testing.md#nothing-allocated) holds it to that.

**Work is done where it shows.** Each scene spends its time where the eye is:

- The Earth has no triangles. Each pixel solves for the sphere, so the horizon is smooth from any height.
- The magazine draws only the thin strip of each stacked page that is not covered by the page above it.
- The galaxy sorts stars by their size on screen: sharp ones go to full resolution, soft gas to a half, a quarter or an eighth.
- Shadows of a book that has not moved are not drawn again.

**Big things arrive in pieces.** The ground of the planet is a picture 86,400 pixels wide, 15 GB if it were loaded whole.
[`stream`](../stream/README.md) keeps the pieces in view inside a fixed budget, fades each one in as it lands and never goes
over.

**The page never waits.** In the browser, shaders compile on the browser's own threads and pictures decode in a worker. A new
scene is shown once its pipelines are ready, so opening one does not freeze the page.

**It knows how long it took.** Every pass is timed on the GPU. The [quality governor](quality.md) reads those times
and changes the level before the frame rate drops.

## Commands

A scene is driven by name and numbers. `Scene::command` takes a word and a list of values, and `Scene::query` answers with
values. The same words work everywhere:

| Where | How |
| --- | --- |
| The window | `cargo run --release -p zenith-view -- planet --cmd sun=5,-60` |
| A picture | `zenith-shot --scene planet --cmd sun=5,-60` |
| A page | `engine.command("sun", [5, -60])` |

A wrong name or a value out of range is an error that says what was expected. Each scene's page lists its commands.

## Errors

Nothing fails quietly. Every error is a type that names the pass, the asset or the command: `ZenithError`, `GraphError`,
`PassError`, `AssetError`, `GpuFault`. A lost device or a shader that will not compile stops the engine and reaches the
host's error handler, and a missing tile is retried, counted and then reported.

## The parts

```mermaid
flowchart TB
  view[view: a window] & web[web: a browser tab] & shot[shot: a picture] --> scenes
  scenes[scenes: planet, pottery, magazine, library, nebula, atlas, pool, diorama] --> pbr & post & fx & stream & gltf
  gltf --> pbr --> post --> core
  fx --> core
  stream --> core
  core[core: graph, camera, assets, input, quality] --> wgpu[wgpu: Metal, Vulkan, WebGPU]
```

A scene depends only on the parts it uses, and a browser build holds only the scenes it names. The planet alone is 207 KB
to download.
