# zenith-stream

A texture larger than memory. The picture lives as a pyramid of tiles, on disk or on a server; only the tiles in view are
loaded, into a budget that never grows.

![The Nile delta from above](../docs/media/map-nile.webp)

The [map](../atlas/README.md) and the [Earth](../planet/README.md) read the same picture: 86,400 × 43,200 pixels, 15 GB if it were
loaded whole, inside 256 MB.

## Use

Describe the pyramid and choose a budget in bytes:

```rust file=atlas/src/lib.rs
let pyramid = Pyramid::earth(TILE_ROOT)?;
let finest = f64::from(pyramid.level_width(pyramid.finest()));
let vt = VirtualTexture::new(gpu, VtConfig::new(pyramid, budget)?)?;
```

On each frame call `VirtualTexture::begin_frame`, ask for what is in view with `VirtualTexture::request_region` or
`VirtualTexture::request`, then `VirtualTexture::update`.

In the shader, one call samples it like any other texture:

```wgsl file=atlas/src/atlas.wgsl
fn fs_map(in: FullscreenOut) -> @location(0) vec4f {
    let offset = in.position.xy - map.half_screen;
    let uv = map.center + offset * map.pixel_uv;
    if (uv.y < 0.0 || uv.y > 1.0) {
        return map.background;
    }
    let color = vt_sample(uv, vec2f(map.pixel_uv.x, 0.0), vec2f(0.0, map.pixel_uv.y));
    return vec4f(srgb_encode(color.rgb), 1.0);
}
```

Add `VirtualTexture::wgsl` to the shader's pieces and `VirtualTexture::layout` to the pipeline.

## How it works

- **Pages.** A tile lands in a page of the pool with a 4-pixel border copied from its neighbours, so filtering never shows a seam,
  and with two smaller levels made on the GPU.
- **A page table** says, for each tile of each level, which page holds it. Where there is none, it points to the nearest
  coarser one, so there is always something to draw.
- **A base** made from the coarsest level is always in memory.
- **Arrivals fade in** over the coarser picture beneath them, so nothing pops.
- **Eviction.** When the pool is full, the page unseen for longest goes first. When a view needs more pages than there are,
  the whole request moves one level coarser until it fits.
- **Failures.** A tile that will not load is tried again 4 times, waiting longer each time, then given up. The coarser level
  stays in its place and `VtStats` counts it.

## Tiles of your own

`Pyramid::new` takes the levels, the tile size and whether the picture wraps around. Tiles are named
`LEVEL/ROW-COLUMN.webp`, and any format the browser and the `image` crate both read will do. `PageDecoder` reads
compressed pages, which upload without being decoded; [`zenith-bake`](../assets/README.md#compressed-pages) makes them.
