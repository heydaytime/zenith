# Zenith in a web page

`zenith-web` is the engine as one JavaScript class. A page gives it a canvas and a scene, and the scene runs.

## A page

Build the engine with only the scenes you need:

```sh
bun tools/build.ts --features pool --out dist-pool
```

`dist-pool/pkg/` holds `zenith.js`, `zenith_bg.wasm` and `zenith.d.ts`. Copy the folder next to your page:

```html
<canvas id="water" style="width: 100%; height: 60vh; touch-action: none"></canvas>
<script type="module">
  import start, { Engine } from "./pkg/zenith.js";

  await start();
  const canvas = document.getElementById("water");
  const engine = await Engine.create(canvas, { scene: "pool", mounts: [["", "assets/"]] });
  engine.set_error_callback((error) => console.error(error));
  engine.start();
</script>
```

Serve it over `https` or from `localhost`; browsers offer WebGPU nowhere else. Where `navigator.gpu` is missing, show a
picture. The demo's [`stage.ts`](../site/stage.ts) is a complete host with fading, resizing and a still picture to fall back on.

## Your own crate in a page

A scene in [a crate of your own](your-first-scene.md#keep-it-in-a-crate-of-your-own) needs three things to become the same `pkg/` folder:

- `crate-type = ["cdylib", "rlib"]` under `[lib]`, and the engine's `[profile.web]`, in your `Cargo.toml`.
- `zenith-web`, without its default features, and `wasm-bindgen`, at the engine's version, as dependencies.
- A start function that names the scene:

```rust
use wasm_bindgen::prelude::wasm_bindgen;
use zenith_web as _;

#[wasm_bindgen(start)]
pub fn start() {
    crate::open();
}
```

```sh
bun tools/build.ts --manifest ../harbor/Cargo.toml --out ../harbor/dist
```

## Options

`Engine.create(canvas, options)` is the only constructor. An unknown option, or a value of the wrong type, fails it.

| Option | Type | Effect |
| --- | --- | --- |
| `scene` | `string` | The scene to start, one of `engine.scenes` |
| `mounts` | `[prefix: string, url: string][]` | Where asset paths load from. The longest matching prefix wins, and its URL replaces it. A path starting with `/`, `https:`, `http:`, `blob:` or `data:` loads as it is. A path no mount serves fails its load |
| `power` | `"high-performance" \| "low-power"` | The graphics card to ask for. Default `"high-performance"` |
| `transparent` | `boolean` | Draw over the page behind the canvas. Fails when the browser cannot. Default `false` |
| `input` | `boolean` | `false` adds no pointer, wheel, touch or key listener. Default `true` |
| `size` | `[width: number, height: number]` | The size of the drawing in device pixels until the canvas is measured. Use it for a canvas created off the page. Default: the canvas's own size |

## Running it

| Call | Does |
| --- | --- |
| `start()`, `stop()` | Runs the engine's own loop, or stops it. The loop pauses by itself while the canvas is off screen |
| `frame(now_ms)` | Draws one frame, for a page that runs its own loop |
| `set_scene(name)` | Switches the scene and frees the old one's textures |
| `command(name, values)` | Sends a [command](how-it-works.md#commands) |
| `query(name, out)` | Fills a `Float32Array` with an answer and returns how many values it wrote |
| `stats()` | Frame rate, GPU time for each pass, memory and the quality in use |
| `set_quality(mode)` | `"auto"`, or a [level](quality.md) to hold |
| `set_max_pixels(n)` | Caps the size of the drawing. Default 6016 × 3384 |
| `set_fixed_size(w, h)`, `clear_fixed_size()` | Holds the drawing at a size, or follows the canvas again |
| `free()` | Drops the engine, its listeners and its memory |

| Read | Is true when |
| --- | --- |
| `engine.presentable` | The scene can be shown, though finer detail may still be loading |
| `engine.ready` | Everything the first view needs has loaded |
| `engine.settled` | Nothing on screen is changing, so a page may stop calling `frame` |
| `engine.paused` | The canvas is off screen |

Show the canvas once `presentable` is true and fade it in over a still picture. The reader then never sees an empty box.

A browser compiles a scene's shaders the first time someone opens the page and keeps them for later visits. That takes a second
or two on most devices and half a minute on an old iPhone. `engine.compiled` goes from 0 to 1 meanwhile: draw a progress bar from it.

## Pictures from the page

Some scenes wear pictures the page draws: the magazine's pages, the covers of the books, the sheets of the paper drawing.
Draw each into an `OffscreenCanvas` and bind it to a slot:

```js
engine.print(16, page);
```

The canvas is copied on the GPU during the call, with nothing encoded or decoded, so the page may reuse it at once.

- `engine.update_print(slot, canvas, left, top)` repaints the part of a bound slot that the canvas covers when it is placed at
  `left`, `top`. Copy only what changed: a whole page costs Safari and Firefox several milliseconds. It returns `false` while the slot is still loading.
- `engine.unbind_texture(slot)` empties a slot and frees its memory.

Each scene's page lists its slots.

## Errors

Set `set_error_callback` before `start`. The engine stops at the first failure and calls it once, in a task of its own, so
the callback may free the engine and make a new one. A graphics card can be taken away at any time, by a driver update or a
laptop switching cards; create the engine again when that happens.

## What a page must allow

| If the page has | It needs |
| --- | --- |
| A Content-Security-Policy | `worker-src blob:` for the picture decoder and `script-src 'wasm-unsafe-eval'` |
| Assets on another host | CORS headers there |

## Size

| Build | Compressed |
| --- | ---: |
| Every scene of the demo | 385 KB |
| The planet | 207 KB |
| The magazine | 200 KB |

`bun tools/build.ts` prints the size of each crate in the build and fails when the total grows past the size recorded in
[`tools/size-ratchet.json`](../tools/size-ratchet.json). `--update-ratchet` records a growth you meant.
