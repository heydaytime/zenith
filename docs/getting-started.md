# Getting started

Zenith opens in a window, in a browser tab, or as a picture on disk. All three run the same scenes.

## What you need

| For | Install |
| --- | --- |
| A window and pictures | [Rust](https://rustup.rs) and a C compiler for the bundled libwebp. Rustup fetches the version in `rust-toolchain.toml` |
| The browser, the Earth and the map | also [Bun](https://bun.sh) 1.4 or newer |

- **macOS:** nothing more. It draws with Metal.
- **Linux:** a Vulkan driver, and a Wayland or X11 session for the window. `vulkaninfo --summary` should name your card.
- **Windows:** a current graphics driver. It draws with Vulkan.

## In a window

```sh
cargo run --release -p zenith-view
```

Always pass `--release`: a debug build is many times slower. The first build takes a few minutes and later ones seconds.

| Do | To |
| --- | --- |
| Drag, scroll, pinch | Move the camera, or touch the water |
| `1` to `9` | Switch scenes |
| Escape | Quit |

The title bar shows the scene, the frame rate and the GPU time of a frame. Name a scene to start there, and send it
[commands](how-it-works.md#commands) with `--cmd`:

```sh
cargo run --release -p zenith-view -- pottery --size 1600x900 --cmd orbit=-0.35,0.12,8.5
cargo run --release -p zenith-view -- pool --cmd rain=0
```

The magazine, the library and the paper drawing are posed on every frame by the page that hosts them, so they open in the
browser and not in the window.

## The rest of the setup

```sh
bun install
bun tools/bootstrap.ts
```

This prepares everything git ignores: the WebAssembly target, `wasm-bindgen` and `wasm-opt`, and about 310 MB of
pictures of the Earth. Each file is checked against a SHA-256. It is safe to run again; it fetches only what is missing
or wrong.

`bun tools/bootstrap.ts --tools` skips the pictures. Every scene except the Earth, the map and the `forge` stress test
works without them. For just the native planet, use `bun tools/bootstrap.ts --planet`. With an existing
tile pyramid, add `--tiles DIR` to use it in place.

Then fly around the planet:

```sh
cargo run --release -p zenith-view -- planet --cmd view=36,16,1600,60,45
```

## In a browser

```sh
bun tools/build.ts --site
bun tools/serve.ts --port 4310 --dir dist-site
```

Open <http://localhost:4310>. This is the [live demo](https://heydaytime.github.io/zenith/), built from your copy. It needs
a browser with WebGPU: a current Chrome or Edge, Safari 26, or Firefox on Windows and macOS.

`dist-site` holds everything the demo needs, the pictures of the Earth included, so any web server can host the folder.

To put a scene in a page of your own, read [Zenith in a web page](browser.md).

## As a picture

`zenith-shot` renders a scene without a window and writes a PNG:

```sh
cargo run --release -p zenith-shot -- --scene pottery --size 3840x2160 --frames 120 --out pottery.png
```

It prints the GPU time of each pass and the memory each kind of resource takes. `--frames` is how many frames to draw first,
so light, water and particles have time to settle. All the pictures in these pages are made this way, by
`bun tools/pictures.ts`.

## When something fails

| You see | Do |
| --- | --- |
| A message that names `bun tools/bootstrap.ts` | Run it. The scene needs a picture you do not have yet |
| `no suitable adapter`, or a failure to create a device | Update the graphics driver. On Linux, install your card's Vulkan package |
| A window that is slow | Check for `--release`. The title bar says whether the GPU is the slow part |
| A grey page in the browser | The browser has no WebGPU, or it is off. The page says so and shows still pictures |
| The first build fails in `wayland` or `x11` on Linux | Install the development packages: `libwayland-dev libxkbcommon-dev` on Debian and Ubuntu |

## Next

- [How it works](how-it-works.md): what happens in a frame.
- [Make your own scene](your-first-scene.md): from one shader to simulated water.
