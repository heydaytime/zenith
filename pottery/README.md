# Pottery

Five stoneware vessels and three lemons on a table, lit by a window. The scene is named `pottery`.

![Stoneware jars, a celadon bowl and lemons in window light](../docs/media/pottery.webp)

```sh
cargo run --release -p zenith-view -- pottery
```

Everything in it is made in code, with no models and no pictures. It shows [`pbr`](../pbr/README.md) and
[`post`](../post/README.md) at work in about 700 lines.

![The jars up close](../docs/media/pottery-jars.webp)

## How it is made

- **The vessels are thrown.** Each is a line of a few points, smoothed and turned around an axis, as on a wheel
  ([`lathe.rs`](src/lathe.rs)). The faint rings a potter's fingers leave are part of the shape. The wall has a thickness, and the
  rim is round.
- **The glaze is dipped.** It stops at a line near the foot and leaves bare clay below. The two have different colours and
  roughness. Dark specks are painted once into a texture ([`glaze.rs`](src/glaze.rs)).
- **The window is real.** Four panels and three bars stand between the sun and the table, out of view. The pattern on the
  wall is their shadow ([`table.rs`](src/table.rs)).
- **The room is a function.** It says how bright the room is in each direction, and `HdrImage::paint` turns that into light. The
  bright shape on each jar is that window, reflected.
- **The lens** is focused on the middle of the table and softens what is far from it.

## Commands

| Command | Arguments |
| --- | --- |
| `orbit` | Yaw and pitch in radians, the distance, then optionally the seconds to fly there |

Drag to walk around the table and scroll to come closer. The view stops before the edges of the room.
