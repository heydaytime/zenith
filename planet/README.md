# Earth

A photographic Earth seen from orbit, from 60,000 km down to 350 km. The scene is named `planet`.

![The Mediterranean from 1,600 km](../docs/media/earth-mediterranean.webp)

```sh
cargo run --release -p zenith-view -- planet
```

It is a camera to fly, or a [stage](#stage): a globe that a page poses on every frame and lays over its own background. Its
pictures come with `bun tools/bootstrap.ts`.

| | |
| --- | --- |
| ![Sunrise from 430 km](../docs/media/earth-sunrise.webp) | ![City lights at night](../docs/media/earth-night.webp) |

## How it draws

- **One fullscreen pass** (`planet.scene`) ray-traces an analytic sphere: limb antialiasing from the miss
  distance, and equirectangular lookups with analytic ray-differential gradients, so there is no mip seam at
  the antimeridian and no pinching at the poles. It writes reverse-Z depth for the ground (sky is at infinity)
  so the shared post stack can reproject: TAA with a jittered camera, bloom, then the finish pass.
- **Atmosphere** after Hillaire 2020: the `planet.atmosphere` pass builds a 256x64 transmittance LUT, a 32x32
  multiple-scattering LUT and a 32x32 ground-irradiance LUT (Rgba16Float) once, and again only when the
  atmosphere parameters change. Sky and aerial perspective (Rayleigh, Mie with the Cornette-Shanks phase, ozone,
  the multiple-scattering LUT, the planet's shadow) are marched into the air table, which every pixel reads.
  Constants are Earth's: ground 6360 km, top 6460 km.
- **The air table** (`src/air.rs`): the eye is always outside the air, so the light a view ray gathers depends only
  on how close the ray passes to the planet's centre and on its azimuth about the eye's axis, measured from the sun.
  256 distances (128 for rays that hit the ground, 128 for rays that pass it) by 128 azimuths (half a turn; the other
  half is its mirror image) hold the whole view. A ray takes 32 steps to the cloud shell, 12 more to the ground or
  to its lowest point, and 24 from there out to space. Three Rgba16Float targets keep the light and transmittance to
  the cloud shell and beyond it. The table is rebuilt when the eye's distance, the angle between the sun and the eye,
  the cloud height or the atmosphere changes, so spinning and zooming a [stage](#stage) rebuild nothing, and an orbit
  camera that moves around the planet rebuilds it each frame.
- **Daytime imagery** with `imagery` on is a [virtual texture](../stream/src/texture.rs) over the tile pyramid in
  `assets/cache/earth-tiles` (10,800 to 86,400 px wide, 900-px WebP tiles). `src/stream.rs` walks a 32x18
  ray grid of the view (and of the flight's destination once a `fly` is 45% done), requests the tiles each
  region needs, and coarsens the whole request one level at a time until it fits the page pool. A page that
  arrives cross-fades from its parent over 0.45 s, so nothing pops. The page pool is allocated on the first
  frame at the budget in force then, 256 MB (56 pages) unless `budget` set another. A `budget` that changes the
  size frees the pool before allocating the new one and reloads the view's pages; the same size does nothing.
  The base every page falls back to is baked from level 0's 72 tiles: those outside the view load after every
  tile the view wants, and the base's mips are rebuilt when loading pauses or 8 frames after the last build.
  A tile that fails to load (a failed fetch or decode) is retried 4 times with a doubling backoff, then given up:
  the view draws its coarser level there, or the 2k day map where a level-0 tile is missing, and the `stream` query
  counts the failed loads and the tiles given up. A tile that
  cannot land in the page pool, or an asset backend that stopped, still fails the frame.
- **Surface**: relief from the packed normal map, softened where the imagery is magnified. Ocean from the water
  mask, its coastline refined from the imagery's blueness where the 8k mask is magnified, with a dark body,
  Fresnel, and a GGX glint whose roughness follows the wind and a 9-km sea state. Bathymetry ramps the
  continental shelf, and shallow turquoise banks take their colour from the imagery.
- **City lights** subtract the Black Marble floor and fade across the terminator. Once the 8k night map is
  magnified, its energy is redistributed into procedural lamps on two scales (towns every 2.4 km, streets
  every 0.7 km): sharp cores with a soft halo, an exponential power spread, and sodium or LED tints. Clouds
  dim and spread them; they feed bloom.
- **Clouds**: a drifting shell with parallax, lit through the transmittance LUT, shadowing the ground. Where
  the cloud map is magnified, coverage is bicubic. Once the noise cells (0.9 cloud texels) span 10 pixels or
  more it is eroded by rotated, band-limited gradient noise into coverage-preserving puffs with sunward
  relief, with puff edges never sharper than a pixel; below that the clouds stay soft.
- **Sun glare** is analytic: a core and a veil lobe, six faint diffraction rays and three lens ghosts,
  all scaled by the sun's transmitted radiance and the fraction of its disc above the limb, so a sunrise
  over the limb flares up smoothly.
- **Sky**: procedural stars with real magnitude counts and blackbody colours, a faint Milky Way, the sun disc
  with limb darkening, and the green airglow layer at 91–97 km.
- **Exposure**: metered on the CPU from a 16x9 ray grid against a daylight model (no GPU readback), adapted in
  log space, snapped on teleports, with manual EV compensation. On a stage it is fixed, so it never breathes.
- **Textures** come from the [bake tool](../bake/src/main.rs) ([layout](../assets/README.md)). The 2k set loads
  first; with `detail` on, the 8k night, clouds, surface and bathymetry maps start loading once all of the 2k
  set is ready, and each replaces its 2k map as it lands, so nothing flashes. Turning `detail` off returns to
  the 2k set at once; the 8k maps it loaded stay in GPU memory. With `imagery` on, the streamed imagery replaces the 2k day map.
- **Minimum altitude** is 350 km. The finest imagery is 463 m per texel; at 1080p and a 40° field of view the
  nadir pixel there covers about 236 m, a 2x magnification the detail layers hide, and oblique ISS-like views
  stay close to 1:1. Lower, every view would be visibly soft.

## Controls

| Input | Effect |
| --- | --- |
| Drag | Spin the globe; the point under the cursor stays under it; release keeps the spin with inertia |
| Wheel, pinch | Zoom toward the cursor, faster at altitude |
| Arrow keys | Pan |
| Shift + Up/Down | Tilt toward the horizon or back to nadir |
| `+` / `-` | Zoom in and out |
| Q / E | Turn the heading |

The view tilts toward the horizon on its own below about 5,000 km. After three idle seconds the globe drifts
slowly unless `drift=0`. Altitude stays within 350..60,000 km.

To film a path of your own from Rust, call `scene.camera_mut().jump(pose)` before each frame. It takes a `GlobePose` in
radians and kilometres. `GlobePose::with_pitch` sets the pitch from straight down. The exposure goes on adapting, as it does in a flight.

## Commands

Angles are degrees, altitudes kilometres. A malformed or out-of-range argument returns `BadCommand`.

| Command | Arguments | Effect |
| --- | --- | --- |
| `view` | lat, lon, altKm[, heading, pitch, roll] | Jump there; pitch 0 looks straight down; snaps exposure |
| `fly` | lat, lon, altKm, seconds[, heading, pitch, roll] | Eased great-circle flight with an altitude arc; heading and pitch default to 0 |
| `sun` | lat, lon | Fix the subsolar point; it still moves with `timelapse` |
| `utc` | hours, dayOfYear | Put the sun where it is at that UTC time and day |
| `timelapse` | hoursPerSecond | Advance the clock (0 stops it) |
| `clouds` | opacity in 0..=1 | Fades the cloud shell and its shadows; 0 skips them |
| `drift` | 0 or 1 | Idle drift, and the clouds' drift while the view moves; 0 holds the clouds still (default 1) |
| `detail` | 0 or 1 | The 2k maps, or the 8k maps once loaded (default 1); may be sent before the first frame |
| `imagery` | 0 or 1 | Streamed daytime imagery (default 1) |
| `budget` | MB in 64..=4096 | Streamed imagery page pool (default 256); may be sent before the first frame |
| `tiles` | 0 or 1 | Tint the imagery by streamed level, for debugging |
| `exposure` | EV | Exposure compensation on top of the automatic exposure |
| `autoexposure` | 0 or 1 | Automatic exposure; off holds a fixed exposure of 1 times the compensation |
| `fov` | degrees in 5..=120 | Vertical field of view |
| `tonemap` | 0 or 1 | AgX or PBR Neutral (default) |
| `bloom` | strength >= 0 | Bloom strength |
| `haze` | scale >= 0 | Scales Mie scattering and absorption; rebuilds the LUTs |
| `sunlight`, `sundisc` | scale >= 0 | Sun intensity; sun disc brightness |
| `relief`, `wind`, `shallow` | >= 0 | Normal-map strength; wind speed (m/s) for the glint; shallow-water tint |
| `cities`, `nightglow` | >= 0 | City-light gain; night-side ambient |
| `cloudopacity` | >= 0 | Cloud opacity |
| `cloudaltitude` | km in 0..=30 | Cloud shell height |
| `cloudshadow` | 0..=1 | Cloud shadow strength |
| `stars`, `milkyway`, `airglow` | >= 0 | Star, Milky Way and airglow brightness |
| `stage` | turn, tilt, distance, cx, cy, side, width, height | Pose the globe as a [stage](#stage) does; `view` or `fly` returns to the orbit camera |
| `sun_view` | x, y, z, not all 0 | Sun direction in stage view space: x right, y up, z toward the viewer |
| `sky` | 0 or 1 | 1 draws space: stars, Milky Way, sun and glare (default). 0 draws none, and the output carries premultiplied alpha |
| `halo` | strength >= 0, opacity >= 0, tint in 0..=1 | With `sky` 0: the glow beyond the limb. Strength scales its light, opacity how much it covers the page, tint blends it toward blue |

## Quality levels

`Scene::set_quality` lowers the render scale, and TAA upscales. The air table is the same at every level.

| Level | Cloud relief and Milky Way | Render scale |
| --- | --- | --- |
| `full` | on | 1 |
| `high` | on | 0.85 |
| `medium` | on | 0.75 |
| `low` | on | 0.65 |
| `minimum` | off | 0.5 |

`Scene::presentable` is true once the 2k maps are loaded, before the streamed imagery; `Scene::ready` waits
for that too. Clouds drift only while the view moves, so a still view settles: `Scene::settled` is true once
the view, atmosphere, finish, TAA settings, size and render scale have stayed the same for 32 frames with the
textures settled, no tile loading, waiting to retry or missing (a tile given up is not missing), and the last
page's cross-fade done.

## Queries

| Query | Values |
| --- | --- |
| `camera` | lat, lon, altKm, heading, pitch |
| `cursor` | lat, lon under the pointer, or NaN when the pointer is off the globe |
| `sun` | subsolar lat, lon, UTC hours, day of year |
| `exposure` | applied exposure, log2 of the automatic exposure |
| `stream` | resident pages, pool pages, loading, missing tiles, resident MB, GPU MB, budget MB, base tiles baked, base tiles total, pages loaded, pages evicted, coarsening bias, failed loads, tiles given up |

## Stage

A page poses the globe itself, and finds the same place under the same pixel as a scene it draws around it with
three.js or SVG:

- The globe is a unit sphere; `lat, lon` sits at `[-cos(φ) sin(θ), cos(θ), sin(φ) sin(θ)]` with
  `φ = lon + 180°`, `θ = 90° - lat`. The globe turns by `Rx(tilt) * Ry(turn)` (radians); the camera sits at
  `(0, 0, distance)` in Earth radii (4.7 at rest) and looks down -z with a 30° vertical field of view.
- The view is a `side`-pixel square centred on `(cx, cy)` in a `width` x `height` canvas, all in CSS pixels, as
  three.js `setViewOffset` places it. Zooming grows `side`; the planet renders an off-axis frustum, and TAA
  reprojects with it. Putting `lat, lon` at the centre takes `turn = -90° - lon`, `tilt = lat`.
- On a stage the scene ignores input and runs no flight, the sun follows the view (`sun_view`, default
  `(-0.62, 0.34, 0.71)`, upper left and in front), exposure is fixed and the vignette is off. Clouds drift while
  the pose changes.
- `sky 0` composites over the page: the canvas is premultiplied, the disc is opaque, and only the halo reaches
  past the limb. TAA keeps the alpha in its own history, and the finish pass keeps every colour within its alpha.

Halos tuned for two page colours:

| Page | `halo` | Look |
| --- | --- | --- |
| Night `#100E0B` | `1.3, 0, 0.5` | A thin blue glow, purely additive |
| Day `#F4F0E6` | `0.7, 1.2, 1` | A thin blue haze; untinted it reads as a white fringe |

GPU time per frame at `full`, `detail 0`, native and flat out:

| View | M5 Max | RTX 3060 Ti | Ryzen 3 3200G (Vega 8) |
| --- | --- | --- | --- |
| Resting stage, 1400x1400 (a 700-CSS-pixel square at DPR 2), `budget 96` | 0.45 ms | 0.62 ms | 8.0 ms |
| Explorer, 1920x1080 at zoom 3, `budget 192` | 0.70 ms | 0.83 ms | 11.5 ms |
| Orbit camera with a moving sun, 1920x1080, the air table rebuilt every frame | 1.03 ms | 1.08 ms | 15.7 ms |
| Explorer, 3024x1964 at zoom 24, `budget 192` | 1.7 ms | | |

The air table takes 0.06 ms to rebuild on the RTX and 0.6 ms on the Vega 8. The Vega 8 machine starts at `high` in Edge, and
the governor raises Explore at 1920x960 to `full` after about 30 seconds, at 60 frames a second.

GPU memory on the M5 Max:

| Setting | GPU memory |
| --- | --- |
| Resting stage, `budget 96` | 212 MB: 63 render targets, 149 textures |
| Same with `detail 1` | 895 MB |
| Explorer, 3024x1964 at zoom 24, `budget 192` | 434 MB: 190 render targets, 244 textures |

An Apple GPU clocks down when paced to the display, so a paced frame reads several times slower than flat out.
At zoom 2 to 8 the 2k clouds are soft; the 8k maps are sharp there but add about 680 MB.

## Running

```sh
cargo run --release -p zenith-shot -- \
  --scene planet --size 1920x1080 --frames 30 \
  --cmd view=24,-78,1400,0 --cmd sun=22,-68
bun tools/build.ts --features planet --out dist-planet
bun tools/serve.ts --dir dist-planet
```

## Scripted flight

A 43-second scripted flight. Each `fly` starts when the previous one lands, so the camera eases in and out of
every leg without a speed jump.

| Time (s) | Command |
| --- | --- |
| 0 | `sun=6,170` |
| 0 | `view=2,150,22000,0` |
| 0 | `fly=10,132,19500,6` |
| 6 | `fly=47,20,1700,8,70` |
| 14 | `timelapse=0.12` |
| 14 | `fly=46.5,24,430,4,66,76` |
| 18 | `fly=46,27.5,420,9,64,80` |
| 20 | `timelapse=0.08` |
| 27 | `timelapse=0.25` |
| 27 | `fly=25.3,51.5,470,7,100,60` |
| 34 | `timelapse=0.04` |
| 34 | `fly=25.2,53,440,3,100,62` |
| 37 | `timelapse=0` |
| 37 | `fly=20,62,23000,6,0,0` |

## Tests

`cargo test --release -p zenith-planet` runs the unit tests, the WGSL checks for both shader compositions, eight
goldens (`tests/golden`, bless with `ZENITH_BLESS=1`; one is a streamed close view of the Bahamas, and two in
`tests/stage.rs` are stages over a dark and a light page, the second off centre and zoomed), a
scripted flight across four continents that must never exceed the streaming budget, keeps the base across
pool changes and ignores an unchanged budget, and a budget sent before the first frame that sizes the only pool
(`tests/budget.rs`), and a
dhat test that steady-state frames with a still camera and a full page pool make no Zenith heap allocation.
`src/stage.rs` checks that the engine's ray through any pixel lands within 1e-4 rad of the place three.js
puts there, across poses, zooms 1 to 24, off-centre squares and non-square canvases. `tests/stage.rs`
also turns a stage slowly and requires it to match a fresh render of the end pose (no smear or ghost), then
holds it still and requires it to stop changing (no shimmer); a stage is presentable before it is ready and
ready before it settles, stays settled while still, and unsettles when it moves.
They need the baked textures, and fail with the bake command when a 2k map is missing. `tests/tiles.rs` runs a
globe whose tile pyramid is missing entirely: every tile is tried 5 times and given up, the globe is ready and
settles, and it draws the same image as with `imagery 0`.

`cargo run --release -p zenith-planet --example reel -- --readme planet/README.md --duration 44` renders the
flight and prints the streaming state each second and the GPU time per pass.
