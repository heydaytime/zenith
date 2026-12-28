# Testing and measuring

Whether a renderer is right is a question about pictures, and whether it is fast is a question about time. Zenith has a tool
for each, and every change goes through them.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p zenith-web --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace --release
bun tools/build.ts
bun run typecheck
bun run lint
bun run docs
```

The tests draw on your graphics card. They need the pictures that `bun tools/bootstrap.ts` fetches.
Cargo runs one test at a time here. Concurrent Vulkan devices can stall a driver during scene setup.

## Reference pictures

A golden test renders a scene and compares it with a PNG kept beside the test:

```rust file=pottery/tests/golden.rs
fn window_light_falls_across_the_table() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = PotteryScene::new(&headless.init())?;
    let spec = RenderSpec::new(960, 540, 60, 1.0 / 60.0);
    let rendered = headless.render(&mut scene, &spec)?;
    assert!(scene.ready());
    assert_golden(
        &golden_dir(),
        "pottery",
        &rendered.image,
        Tolerance::default(),
    )?;
    Ok(())
}
```

When they differ, the test writes what it drew and a picture of the difference to `tests/golden/failures`. To accept a
change you meant, store the new picture and look at it before you commit:

```sh
ZENITH_BLESS=1 cargo test --release -p zenith-pottery
```

Two graphics cards never agree on every pixel, so a comparison allows a small error: a mean of 1.5 levels out of 255, and one
pixel in a hundred that differs by more than 16. Metal and Vulkan use the same references.

## Shaders

Each scene has a test that runs its shaders through a validator, with no graphics card needed:

```rust file=pool/src/lib.rs
fn pool_shader_is_valid_wgsl() {
    shader::check_wgsl("pool", &PARTS).unwrap();
}
```

The check also refuses a shader that copies a whole struct with a `vec3f` in it out of a storage buffer and passes the copy to a
function. That is valid WGSL, but Adreno 8 phones scramble every member after the first. Its message says how to write it instead.

## Nothing allocated

A running scene allocates no memory from the heap. [`lab/tests/alloc.rs`](../lab/tests/alloc.rs) and its siblings count every
allocation over 120 frames and find the line of code each came from. One made by Zenith fails the test.

## Speed

```sh
cargo run --release -p zenith-bench -- --scene planet --size 1920x1080,3840x2160
```

This prints the median and the 95th percentile of the frame time, and the GPU time of each pass. `--pace flat`, the default,
draws as fast as the card allows. `--pace 60` waits for a 60 Hz display; an Apple GPU then slows its clock, and each frame
reads several times longer than flat out.

`bun tools/speed.ts` measures the scenes in the [front page's table](../README.md#how-fast) three times each, keeps the
best median, and writes the table.

## Anti-aliasing and upscaling

```sh
cargo run --release -p zenith-fidelity -- --paths planet-slow,magazine-fast --scales 0.5,0.67
```

This flies a camera along fixed paths at each render scale and compares what anti-aliasing made with the truth: the same
frames drawn at sixteen times the pixels and shrunk. It scores the picture in motion, eight frames after stopping and at rest:

| Column | Is |
| --- | --- |
| `error`, `psnr`, `ssim` | How far the picture is from the truth. Lower is better for `error`, higher for the others |
| `edges` | How far its edges are from the true ones. Lower is better |
| `detail` | Its sharpness as a share of the truth's. 1 is right, less is blurred |
| `shimmer` | How differently from the truth it changes between two frames in motion. Lower is better |
| `flicker` | How much a still picture changes from frame to frame. Lower is better |

The truth is kept in `target/fidelity`. Delete it after a change to what a scene draws. `--save` stores the pictures it scored.

## In the browser

```sh
bun tools/build.ts
bun tools/serve.ts --port 4310
```

| Page | Shows |
| --- | --- |
| `/` | Any scene with live numbers. Digits switch scenes, `[` and `]` change the level, `H` hides the numbers |
| `/bench.html` | Every scene's frame times, missed frames and headroom |
| `/check.html` | The life of the engine: pausing off screen, resizing, losing the card, cleaning up |
| `/quality.html` | The governor under load that rises and falls |
| `/magazine.html` | The magazine under a scripted hand |
| `/atlas.html` | How long the map takes to load and settle |
| `/stage.html` | The planet drawn over a page |

`bun tools/browse.ts --page 'bench.html?auto=1&name=mine' --wait mine.json` opens a page in Chrome, waits for the report it
sends back and closes the browser. Reports land in `reports/`. On Linux the command uses `google-chrome`
with Vulkan. Supply a display, for example with `xvfb-run -a` on a machine without a screen.

## Compare two pictures

```sh
cargo run --release -p zenith-shot -- compare one.png two.png --diff difference.png
```
