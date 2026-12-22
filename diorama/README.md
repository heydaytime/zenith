# Paper

A flat, layered drawing stood up as sheets of lit paper. The scene is named `diorama`.

![A landscape of cut paper](../docs/media/paper.webp)

It is a puppet. The host binds a picture for each layer, then sends every sheet's place on each frame; the scene knows nothing of
timing, easing or keys. In the [demo](https://heydaytime.github.io/zenith/#paper) that host is
[`site/shows/diorama.ts`](../site/shows/diorama.ts).

## The picture

- Each row of `sheets` is one copy of one layer, drawn in the order given. A sheet at depth 0 lies on the wall's
  plane; one unit of depth stands 240 scene pixels nearer the eye, which is 2,600 away.
- At rest, with `look` at zero, every sheet lands exactly where the flat drawing puts it, whatever its depth. A turn
  slides the sheets past each other by their depth and leans in a little, so the frame's edge stays covered.
- Before each sheet comes its shadow: 12 taps of the print's own alpha, spread and offset by the sheet's lift. A lit
  rim follows the print's edge. `rack` puts each sheet out of focus by its distance from depth 0.25.
- Behind the sheets is a wall of `ink` with a glow of `shade`. Over them come the lamp's pool of light, a vignette, dust
  motes and a dither.
- Blending happens in sRGB values, as a browser blends an SVG, so `over`, `multiply` and `screen` match the drawing.
  The light is applied to linear values.

## Commands

| Command | Arguments |
| --- | --- |
| `stage` | the crop x, y, width, height, then `ink`, `shade` and mote colours in sRGB 0 to 1, then the glow's x, y and radius (0 for none) |
| `look` | yaw and pitch (−0.35 to 0.35), dolly in scene pixels, rack in scene pixels of blur, the clock in seconds that moves the motes |
| `sheets` | at most 512 rows of `SHEET_VALUES` numbers |

A row of `sheets` holds, in order:

| Numbers | Meaning |
| --- | --- |
| 4 | The copy's turn and scale: a, b, c, d |
| 4 | The layer's place: x, y, then its scale across and down |
| 4 | The copy's x and y, its depth, its opacity |
| 4 | The rectangle its print covers, in the copy's own units: x, y, width, height |
| 4 | The window it shows through, in the layer's units: left, top, right, bottom |
| 4 | The rectangle its mask covers, in the layer's units; a width of 0 is no mask |
| 4 | How far the print's edge pixels run on past it: left, top, right, bottom |
| 4 | Lift, shadow strength, rim strength, blur |
| 2 | The print's slot, then the blend: 0 over, 1 multiply, 2 screen |

A wrong count, a number that is not finite, or a slot or blend out of range fails the whole command with
`ZenithError::BadCommand` and leaves the last sheets in place.

## Prints

Slots 0 to 63 hold the layers' prints, and slot 64 + n masks the print in slot n by its alpha. `Scene::prints` is
`Prints::Layers`: prints hold premultiplied sRGB values and are sampled as they are.

## Cost

A frame is one pass over the sheets and one over the picture. `zenith-bench` on an Apple M5 Max, flat out:

| Sheets | 1920x1080 | 2560x1440 |
| --- | --- | --- |
| 9, a usual scene | 0.7 ms | 1.2 ms |
| 45, each a quarter of the frame | 2.9 ms | 5.2 ms |

`Scene::at_rest` is true 6 frames after the last change and `Scene::settled` 32 frames after it.
