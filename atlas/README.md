# Map

The whole Earth as one flat picture of 3.7 billion pixels, from the globe down to a coastline. The scene is named `atlas`.

![The Nile delta from above](../docs/media/map-nile.webp)

```sh
cargo run --release -p zenith-view -- atlas --cmd view=33.5,28.6,3.2
```

It is a thin scene over [`stream`](../stream/README.md): one pass, one sample for each pixel, and a view that asks for the tiles it
needs. Its pictures come with `bun tools/bootstrap.ts`.

## Controls

Drag to move and scroll to zoom toward the pointer. When zooming in, the next level is requested early, so it is often there
before it is needed.

## Commands

| Command | Arguments |
| --- | --- |
| `view` | Longitude, latitude, zoom |
| `fly` | Longitude, latitude, zoom, seconds |
| `budget` | Megabytes of memory for tiles, 256 by default |
| `debug` | 1 tints each tile by its level |
| `blend` | 0 turns off the fade of arriving tiles |
| `probe` | 1 shows a test card that proves pictures decode to the same pixels everywhere |
| `ktx2` | Level width, first row and column, rows, columns, rounds: times the upload of compressed pages |

## Queries

| Query | Values |
| --- | --- |
| `view` | Longitude, latitude, zoom |
| `stats` | Pages resident, pages in the pool, loading, loaded, evicted and cancelled so far; MB resident, MB on the GPU, MB of budget; base tiles baked and in all; pixels of the finest level per screen pixel; tiles wanted; loads started |
