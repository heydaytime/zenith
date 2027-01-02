# zenith-headless

Renders any scene without a window, reads the picture back and compares it with another. The tests, `zenith-shot`,
`zenith-bench` and `zenith-fidelity` are built on it.

## Use

```rust file=pool/tests/golden.rs
fn raindrops_cross_the_pool_and_bend_its_light() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = PoolScene::new(&headless.init());
    let spec = RenderSpec::new(960, 540, 300, 1.0 / 60.0);
    let rendered = headless.render(&mut scene, &spec)?;
    assert_golden(&golden_dir(), "pool", &rendered.image, Tolerance::default())?;
    Ok(())
}
```

| Type | For |
| --- | --- |
| `Headless` | A graphics card, an asset server and a clock |
| `RenderSpec` | Size, number of frames, seconds per frame, quality |
| `Rendered` | The picture, and the CPU time per frame |
| `Reel` | The pictures of a film on their way back from the graphics card |
| `RgbaImage` | A picture: save, load, read a pixel |
| `FileAssets` | Assets from a folder. `ZENITH_ASSETS` names another one |

Time moves by the same step on every frame, so a render does not depend on how fast the machine is.

`render` and `read` wait for each picture. To export a film, call `Headless::record` with a `Reel` that holds a few pictures, and the next
one is drawn while the last is on its way back. It gives you each picture's RGBA bytes in order. Call `finish` after the last frame
for those still in flight.

`FileAssets` decodes WebP images on its workers. The bundled libwebp initializes its decoder tables under a lock. It writes directly into the RGBA buffer that goes to the GPU.

`assert_golden` compares a picture with the one on disk; [Testing](../docs/testing.md#reference-pictures) explains it. `compare`
answers with the numbers alone.
