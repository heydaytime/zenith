# Water

A tiled pool in sunlight. Touch it and the ripples spread, meet and bend the light on the bottom. The scene is named `pool`.

![Sunlight through water onto pool tiles](../docs/media/pool.webp)

```sh
cargo run --release -p zenith-view -- pool
```

It is the smallest scene that does something real, about 340 lines, and [Make your own scene](../docs/your-first-scene.md#water) builds
it step by step.

## How it draws

- **The water** is a grid of 256 × 144 points, each with a height and a speed. `move_water` pushes every point toward its
  neighbours, once per frame, on the GPU. The curve is measured over all eight neighbours, so ripples stay round.
- **A slow swell** of seven waves is added on top, so the surface is never still.
- **The light** follows from the surface. The slope says where a ray lands on the tiles, and the way neighbouring slopes
  differ says how tightly rays are packed there. That density is the bright net on the bottom.
- **The tiles** are seen through the same slope, so they sway with the water.

## Commands

| Command | Arguments |
| --- | --- |
| `rain` | Seconds between drops, 1.4 by default. 0 stops the rain |
