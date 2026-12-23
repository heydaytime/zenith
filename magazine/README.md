# Magazine

A physically lit, perfect-bound magazine to hold, open and leaf through. The scene is named `magazine`.

![A page in mid-turn](../docs/media/magazine-turning.webp)

It is a puppet. The host poses it with commands, binds the pages to its slots and asks it where things are with queries; the scene
keeps no input of its own. In the [demo](https://heydaytime.github.io/zenith/#magazine) that host is
[`site/shows/magazine.ts`](../site/shows/magazine.ts).

![The magazine held upright](../docs/media/magazine-cover.webp)

## The book

The book frame has its origin at the centre of the closed book: +X runs from the spine to the fore-edge, +Y to
the head, +Z out of the front cover. The cover is 0.75 wide by default (`format` sets it, 0.5 to 1) by `HEIGHT`
1.0, and the book is `thickness`
deep (0.0825 by default, 0.01 to 0.2). It is made of sheets in this order: the front cover, the leaves (2 to 64,
16 by default), the back cover, and a square spine wrapped around the block.

- The covers are `cover_thickness` thick: 3.5% of the book, between 0.0008 and 0.003. The leaves share the
  rest equally, so paper has thickness and nothing interpenetrates.
- `Book::layout_into` turns the commands into a `Layout`, one `SheetShape` per sheet. Each sheet's turn becomes
  a weight from 0 (closed) to 1 (turned). The weights are a monotone prefix: a leaf never lies past the one
  before it.
- The spine rolls with the share of the book's thickness that is turned, so the block fans around it as it
  would in the hand. Each sheet leaves the glue line on a gutter arc blended between its closed and its turned
  stack, then runs straight to the fore-edge. Closed to open is one continuous motion.
- A leaf's free part is a developable cylindrical curl. `bend` is the curl's total angle across the page;
  `skew` tilts the curl's axis so a corner peels first. Each sheet's curl is clamped so it never passes the
  sheet above it.
- `SheetMesh::sheet` is one shared mesh: a hinge region, a free region, and the fore-edge, head and tail faces.
  The vertex shader places it for every sheet from the packed `SheetGpu`. The CPU and the GPU evaluate the
  same shape, so `pick` agrees with the pixels on bent leaves. Its indices run top face, edges, bottom face, so
  a `Span` draws the edges and the end columns of each face: `buried::spans` gives a resting sheet under a
  neighbour only the strip its stair-stepped fore-edge leaves exposed.
- `binding 1` mirrors the book for a right-to-left binding. Queries still take and return points in the
  left-to-right book frame.

## Commands

| Command | Arguments |
| --- | --- |
| `camera` | eye x, y, z, target x, y, z, optionally up x, y, z, then the vertical field of view in degrees (1 to 150) |
| `book` | position x, y, z, rotation quaternion x, y, z, w, uniform scale above 0 |
| `binding` | 0 for the spine on the left, 1 for the spine on the right. Resets the history |
| `format` | the cover's width, 0.5 to 1 of its height |
| `thickness` | 0.01 to 0.2 |
| `leaves` | a whole number, 2 to 64. Resets the history |
| `cover` | the front cover's opening angle, 0 to pi |
| `back` | closing angle of the back cover, 0 to pi, constrained by the last leaf |
| `leaf` | index, turn 0 to pi, optionally bend (-2 pi to 2 pi) and skew (-1.2 to 1.2) |
| `table` | sRGB red, green, blue, 0 to 1: the table's colour at the centre of the light pool |
| `paper` | sRGB red, green, blue, 0 to 1 |
| `exposure` | stops, -16 to 16 |
| `key` | intensity 0 to 16, optionally the softbox size 0.05 to 4 |
| `fill`, `kicker` | intensity 0 to 16 |
| `env` | intensity 0 to 16, optionally the rig's rotation about +Y in degrees |
| `focus` | f-stop (0 turns depth of field off), optionally the focus distance; 0 or less focuses on what the centre of the view sees, or the book's centre while that is a sheet in mid-turn |

A value out of range fails with `ZenithError::BadCommand`, naming what the command expects.

## Prints

`Scene::bind_texture`, `Engine.print(slot, canvas)` in the browser and `zenith-shot --texture SLOT=PATH`
bind an image to a slot. It loads as sRGB with mipmaps and trilinear, 16x anisotropic filtering. A slot bound
again keeps showing its print until the new one has loaded, and the frame after releases the old texture once
no other slot uses it. `Scene::unbind_texture` and `Engine.unbind_texture(slot)` empty a slot at once. A face
with nothing bound shows plain stock.

| Slot | Face |
| --- | --- |
| 0 | front cover, outside |
| 1 | front cover, inside |
| 2 | spine |
| 3 | back cover, outside |
| 4 | back cover, inside |
| 16 + 2i | leaf i, front |
| 17 + 2i | leaf i, back |

A print fills its face with u from the spine side to the fore-edge as the reader sees it, and v from the head
down.

`Engine.update_print(slot, canvas, left, top)` repaints a slot's print in place, for artwork that changes while the reader
looks. The `OffscreenCanvas` covers the part of the bound image from `left`, `top`, or all of it from 0, 0. The canvas is copied on the GPU into the
same texture (`copyExternalImageToTexture`, sRGB, straight alpha, top row first), and the mips are regenerated
before the next frame draws; no image is encoded, decoded or allocated. It returns `false` while the bound image
is still loading and throws when:

- the slot is not a magazine slot, or nothing is bound to it;
- it shares its texture with another slot (`ZenithError::Slot` with `SlotProblem::Shared`); bind each slot its
  own image;
- the bound image failed to load;
- the canvas is empty, or reaches past the bound image from `left`, `top`;
- the browser refuses the copy, for example from a canvas that drew a cross-origin image.

A repainted texture no longer stands for its URL: binding the same URL again loads it afresh, and the slot shows
plain stock until it lands. To restore the original, repaint the slot with it.

## Queries

| Query | In | Out |
| --- | --- | --- |
| `project` | a book-frame point x, y, z | NDC x, y and clip w |
| `face` | a slot | the face's four corners in NDC x, y and clip w, in print order: (0, 0), (1, 0), (1, 1), (0, 1) |
| `pick` | NDC x, y | part, leaf (-1 for none), u, v, distance from the eye |

`pick` returns a `Part`: 0 nothing, 1 table, 2 and 3 the front cover outside and inside, 4 spine, 5 and 6 the
back cover outside and inside, 7 and 8 a leaf's front and back, 9 the page edges. It tests the shared surface
grid of every visible sheet, so it is exact on bent and skewed leaves. A flat free region is one quad and a
ruled one keeps only its first and last rows.

## How it draws

- **Shadows**: one 2048-texel orthographic map from the key, fitted to the book and its widest penumbra. The key casts soft shadows
  that widen with the distance from the occluder (PCSS). The map is redrawn only on a frame where the sheets,
  the book's placement or the key moved.
- **Motion pass**: depth, velocity and the printed surface in each pixel (a sheet's face; 0 for the table and the page
  edges) for TAA and GTAO.
- **Shadow mask** (`src/mask.rs`, `src/shaders/mask.wgsl`): the PCSS shadow of every visible surface, evaluated once
  per 2x2 (or 4x4) block of pixels from the motion pass's depth into an `Rg16Float` target of shadow and view
  distance. The lit pass upsamples it with weights that reject taps at another depth.
- **Reflection**: the book drawn mirrored in the table at half resolution, blended in by the lacquer's Fresnel.
  A depth-only pass draws the mirrored sheets first, so each reflected pixel is shaded once, with one hard
  shadow sample. The pass is skipped when the level turns it off, and when `reflection::mirror_hidden` shows
  the book hides its own image: every sheet at rest, the book lying flat above the table, the eye over it.
- **Lit pass**: the table, then each sheet with its prints. The rig is a key softbox, a kicker strip, a fill
  and a procedural studio environment, baked when the rig's `Studio` changes into a specular cube (GGX
  samples rising with the square root of each mip's roughness, up to 384) and an irradiance cube (256 samples)
  (`src/env.rs`).
  - Covers have a clearcoat with orange peel, so the kicker's highlight glides across them.
  - Pages are uncoated: fibre, a grazing sheen, and light through the sheet that carries a ghost of the
    other side's print.
  - The page edges show stacked sheets.
  - The table is dark lacquer in a pool of light, blurred in the reflection by distance. `table` names the
    colour the table shows at the centre of the pool, after tonemapping.
  - A print is sampled at 0.7 of the output pixel's footprint (`PRINT_FOOTPRINT`), so its mip level keeps small text
    crisp. At render scale 1 the lookup leaves out the frame's jitter; below it the jitter stays, and TAA gathers the
    text at full resolution.
- **Post**: GTAO, TAA, bloom, subtle depth of field, a filmic tonemap and grain, from `zenith-post`. TAA smooths the
  edges of the sheets and leaves the inside of a printed face as the lit pass drew it
  (`PostStack::surface_velocity`).
- **Graphs**: one per `render::Variant`, depth of field and GTAO on or off. A graph used before is kept with
  its pipelines and its targets released (`Graph::release_targets`), so switching back compiles nothing. A
  graph used for the first time replaces the one on screen once its pipelines have compiled, and the scene is
  not settled until then.

## Quality levels

`Scene::set_quality` (`src/quality.rs`). Effects drop before resolution, and the render scale never falls below
1.5 render pixels per CSS pixel (`TEXT_DENSITY`), so 12 CSS px text keeps 18 px on a 2x display and full
resolution on a 1x one.

The levels govern motion. Once the look (book, leaves, camera and lights) has held for 6 frames, `Scene::at_rest` is
true: the book draws at render scale 1 with the `full` level's shadow search, taps, mask and GTAO, whatever the level.
The reflection and depth of field keep the level's setting, so coming to rest switches no graph.

| Level | Shadow search, filter taps | Shadow mask | GTAO slices x steps | Reflection | Depth of field | Render scale |
| --- | --- | --- | --- | --- | --- | --- |
| `full` | 12, 16 | 1 per 2x2 pixels | 3 x 4 | yes | yes | 1 |
| `high` | 8, 10 | 1 per 2x2 pixels | 2 x 4 | yes | yes | 1 |
| `medium` | 8, 10 | 1 per 4x4 pixels | 2 x 3 | no | yes | 1 |
| `low` | 6, 8 | 1 per 4x4 pixels | 1 x 3 | no | no | 0.85 |
| `minimum` | 6, 8 | 1 per 4x4 pixels | off | no | no | 0.75 |

## Settled

`Scene::settled` is true once the commands, prints, size, render scale and level have stayed the same for 32
frames: open on a page, the magazine settles; a turn, a camera move or a level change unsettles it.

## Tests

- `tests/golden.rs`: closed, cover half open, open with a leaf mid-turn, and held mirrored, against the PNGs in
  `tests/golden`. The prints are the WebP fixtures in `tests/fixtures`.
- `tests/alloc.rs`: still, leafing and reprinting frames allocate nothing in a `zenith` crate.
- `tests/frames.rs`: switching depth of field keeps both graphs compiled and one graph's targets; a still book
  draws its shadow once.
- `tests/sharpness.rs`: a page of fine stripes at rest keeps over half of its print's contrast at every level.
- `tests/rebind.rs`: 200 rebinds of one slot leave GPU memory where it started, and a rebound slot shows its
  print until the new one has loaded.
  Rewriting a print regenerates every mip without new GPU memory. A bound print cannot be shared while writing.
- `src/pick.rs`: `project` and `pick` agree on the closed book, the corners, an open spread, a bent leaf and a
  mirrored binding, and the collapsed quads pick what the full grid picks.
- `src/buried.rs`: every face a span leaves out lies on its neighbour's face. `src/reflection.rs`: the mirror
  counts as hidden only for a flat, still book seen from above its footprint.

## A hand to turn it

[`site/shows/leafing.ts`](../site/shows/leafing.ts) turns a pointer into page turns. It maps a `pick` and a position to `cover` and `leaf`
commands, with springs that settle a page let go in mid-turn. It knows nothing of the engine, so it can be lifted into another page
as it is. [`site/shows/magazine-prints.ts`](../site/shows/magazine-prints.ts) draws the pages into canvases.
