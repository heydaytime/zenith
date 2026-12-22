<div align="center">

<a href="https://heydaytime.github.io/zenith/"><img src="docs/media/loop.webp" width="100%" alt="Zenith drawing the Earth at dusk, pottery in window light, a magazine being leafed through, water and a galaxy" /></a>

# Zenith

**A real-time GPU engine in Rust. The same code runs on the desktop and in a browser tab.**

[Live demo](https://heydaytime.github.io/zenith/) · [Get started](docs/getting-started.md) · [How it works](docs/how-it-works.md) · [Make your own scene](docs/your-first-scene.md) · [Changelog](CHANGELOG.md)

</div>

Zenith draws a planet you can fly down to, a magazine whose pages bend like paper, four million stars that are
simulated on every frame, and a table of pottery in window light. Each is a scene of a few hundred to a few thousand
lines on one shared core. That core gives a scene a render graph, streaming, particles, physically based light and a
full set of camera effects, and it holds the frame rate on whatever machine it lands on.

It is written in Rust on [wgpu](https://wgpu.rs): Metal on a Mac, Vulkan on Linux and Windows, WebGPU in the browser.

## What it draws

Every picture here is a frame from the engine. Choose one to open that scene in your browser.

| [![The Earth at dusk with city lights over Africa and Europe](docs/media/earth-dusk.webp)](https://heydaytime.github.io/zenith/#earth) | [![Stoneware jars, a celadon bowl and lemons in window light](docs/media/pottery.webp)](https://heydaytime.github.io/zenith/#pottery) |
| --- | --- |
| **[Earth](planet/README.md).** A sphere solved for every pixel, real scattering in its air, and an 86,400-pixel-wide photograph streamed onto it. | **[Pottery](pottery/README.md).** Clay, glaze and lemons by a window. The highlight on each jar is the window, reflected. |
| [![A page of a magazine in mid-turn](docs/media/magazine-turning.webp)](https://heydaytime.github.io/zenith/#magazine) | [![A row of cloth and leather books](docs/media/library.webp)](https://heydaytime.github.io/zenith/#library) |
| **[Magazine](magazine/README.md).** Every leaf has a thickness, bends, and lets a little light through. | **[Library](library/README.md).** Linen, leather, paper and foil, woven in the shader. |
| [![A spiral galaxy of particles](docs/media/galaxy.webp)](https://heydaytime.github.io/zenith/#galaxy) | [![Sunlight through water onto pool tiles](docs/media/pool.webp)](https://heydaytime.github.io/zenith/#water) |
| **[Galaxy](nebula/README.md).** Four million particles, simulated and drawn on the graphics card. | **[Water](pool/README.md).** Ripples you can touch, and the light they bend onto the tiles. |
| [![The Nile delta from above](docs/media/map-nile.webp)](https://heydaytime.github.io/zenith/#map) | [![A landscape of cut paper](docs/media/paper.webp)](https://heydaytime.github.io/zenith/#paper) |
| **[Map](atlas/README.md).** 3.7 billion pixels behind 256 MB of memory. | **[Paper](diorama/README.md).** Flat drawings stood up as sheets, each with its own shadow. |

## How fast

A 120 Hz display leaves 8.3 ms for each frame, and a 60 Hz one 16.7 ms. These are the median GPU times of whole
frames at full quality and full resolution, with nothing upscaled:

<!-- speed -->
| GPU time per frame, Apple M5 Max | 1080p | 4K |
| --- | ---: | ---: |
| Earth, with its air and streamed ground | 0.80 ms | 2.80 ms |
| Pottery: soft shadows, reflected room, depth of field | 1.59 ms | 5.32 ms |
| Magazine, open on the table | 1.36 ms | 5.07 ms |
| Galaxy of four million particles | 2.90 ms | 4.93 ms |
| Water | 0.93 ms | 3.66 ms |
| 3.7-gigapixel map | 0.04 ms | 0.17 ms |
<!-- /speed -->

- **Nothing is allocated per frame.** Once a scene is running, the engine makes no heap allocation. A test fails if it does.
- **It is small.** The engine and eight scenes are 385 KB to download, compressed, as WebAssembly.
- **It adapts.** On a slower machine the [quality governor](docs/quality.md) lowers effects first and resolution last, and
  raises them again when there is room.

`bun tools/speed.ts` measures this table on your machine.

## Start in one command

With [Rust](https://rustup.rs) installed:

```sh
git clone https://github.com/heydaytime/zenith
cd zenith
cargo run --release -p zenith-view
```

A window opens on the water. Touch it with the mouse, press `2` for the pottery and Escape to leave. The first build
takes a few minutes.

The Earth, the map and the browser build need [Bun](https://bun.sh) and one more step, which downloads about 310 MB of
pictures of the Earth and the WebAssembly tools:

```sh
bun install
bun tools/bootstrap.ts
cargo run --release -p zenith-view -- planet
```

[Getting started](docs/getting-started.md) covers the browser, pictures from the command line, and what to do when
something fails.

## Your own scene

A scene is a type with two methods. One moves the world; the other draws it. This is the whole of the second one for
[`hello.rs`](view/examples/hello.rs), which fills a window with a sky:

```rust file=view/examples/hello.rs
    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let (time, scale) = (cx.time, cx.render_scale);
        self.graph.render(cx, &(), |extent| {
            self.history.uniform(&self.camera, extent, time, scale)
        })?;
        Ok(())
    }
```

```sh
cargo run --release -p zenith-view --example hello
```

[Make your own scene](docs/your-first-scene.md) starts there and ends with the pool of water above.

## The guide

| Read | To learn |
| --- | --- |
| [Getting started](docs/getting-started.md) | Installing, the window, the browser, pictures from the command line |
| [How it works](docs/how-it-works.md) | What happens in a frame, and why it is fast |
| [Make your own scene](docs/your-first-scene.md) | From one shader to simulated water, step by step |
| [Zenith in a web page](docs/browser.md) | The JavaScript engine: options, commands, lifecycle |
| [Quality](docs/quality.md) | How the engine holds a frame rate, and how a scene takes part |
| [Testing and measuring](docs/testing.md) | Reference images, allocations, benchmarks, download size |
| [Contributing](CONTRIBUTING.md) | Reporting a bug, and the rules of the code |

| Part | What it gives a scene |
| --- | --- |
| [`core`](core/README.md) | The render graph, cameras, input, assets, memory tracking, pipelines |
| [`pbr`](pbr/README.md) | Physically based materials, light from a surrounding image, soft shadows, a thousand point lights |
| [`post`](post/README.md) | Anti-aliasing, depth of field, occlusion, motion blur, exposure, bloom, colour |
| [`fx`](fx/README.md) | Particles by the million, simulated in compute shaders |
| [`stream`](stream/README.md) | Images far larger than memory, loaded a piece at a time |
| [`gltf`](gltf/README.md) | glTF models |
| [`view`](view/README.md) | A window for any scene |
| [`headless`](headless/README.md) | Any scene rendered to an image, and image tests |
| [`web`](docs/browser.md) | The engine as a JavaScript class |
