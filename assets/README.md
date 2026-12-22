# Pictures of the Earth

The planet's daytime colour, city lights, clouds, relief, water and ocean depth, and the tiles that the planet and the map
stream. They are too large for git: `bun tools/bootstrap.ts` downloads them from a release into the ignored `cache` folder beside
this page and checks each against its SHA-256.

`zenith-bake` made them from public sources, and can make them again:

```sh
bun tools/bootstrap.ts --bake
```

It downloads about 520 MB of sources the first time, takes ten seconds after that, and fails on a source that has changed. Two
runs produce the same bytes. `manifest.json` in `earth` lists every file with its size and SHA-256.

## Layout

Every output is equirectangular (plate carrée): longitude -180° at the left edge to 180° at the right, latitude
90° at the top row to -90° at the bottom, pixel centres at half-pixel offsets. Each map comes at 8192x4096
(`8k`) and 2048x1024 (`2k`). All resampling is separable Lanczos-3 in linear values, wrapping across the
antimeridian and clamping at the poles, so the left and right edges join without a seam.

| File | Bytes | Format | Channels and values |
| --- | ---: | --- | --- |
| day-8k.jpg | 6,275,382 | JPEG q90, 4:4:4 | RGB, sRGB colour |
| day-2k.jpg | 572,861 | JPEG q90, 4:4:4 | RGB, sRGB colour |
| night-8k.jpg | 3,063,712 | JPEG q90, 4:4:4 | RGB, sRGB colour |
| night-2k.jpg | 264,131 | JPEG q90, 4:4:4 | RGB, sRGB colour |
| clouds-8k.jpg | 9,186,206 | greyscale JPEG q90 | one channel, linear coverage 0 to 1 |
| clouds-2k.jpg | 753,524 | greyscale JPEG q90 | one channel, linear coverage 0 to 1 |
| surface-8k.png | 16,561,837 | 8-bit RGB PNG | R, G normal; B water; linear |
| surface-2k.png | 1,292,909 | 8-bit RGB PNG | R, G normal; B water; linear |
| bathymetry-8k.png | 8,587,379 | 8-bit greyscale PNG | one channel, linear relative depth |
| bathymetry-2k.png | 782,372 | 8-bit greyscale PNG | one channel, linear relative depth |

Formats are ones both the browser's image decoder and the Rust image crate read. Colour maps load as sRGB
textures. Clouds, surface and bathymetry are data: load them as linear (unorm) textures, and on the web decode
them with colorSpaceConversion "none". The PNGs carry no colour-space chunk and no alpha channel, so the
browser's alpha premultiplication cannot alter them; a decoder that returns RGBA fills alpha with 1.

Measured alternatives: day at 4:2:0 chroma is 4.9 MB against 6.3 MB at 4:4:4, a difference the size budget
absorbs, and clouds as PNG are 20 MB against 9.2 MB as JPEG.

### day

NASA Blue Marble Next Generation, topography and bathymetry, August 2004: the 21600 level of the
[tile pyramid](#streamed-tiles) (288 WebP tiles of 900 px, named by row then column, 12 rows
by 24 columns), assembled into one 21600x10800 image and resampled. Cloud-free, with shaded sea floor.

### night

NASA Black Marble 2016 colour map (13500x6750). The source's own background stays in: oceans are near black and
land a faint blue grey. A shader that wants the lights alone should subtract or threshold that floor.

### clouds

The NASA Blue Marble cloud layer (8192x4096, so the `8k` map is the source pixels unresampled). Value 255 is
full cover. The source shows the East Antarctic interior as bright cover.

### surface

- R, G: the tangent-space normal of the land relief. With `n` the unit normal, R = n.x / 2 + 0.5 and
  G = n.y / 2 + 0.5 over 0 to 1, so flat is (128, 128) and n.z = sqrt(1 - x² - y²) points up out of the
  surface. +X points east (right in the image) and +Y points north (up in the image, towards row 0), the
  OpenGL convention. Lit from the upper left, a slope facing north-west is bright.
- B: water fraction, 1 for ocean and large lakes, 0 for land. Coastlines are antialiased: the mask is drawn
  at 21600x10800 and resampled.
- Vertical exaggeration 12 (the bake tool's `EXAGGERATION`). Heights come from GEBCO 2008 elevation as NASA
  publishes it (8 bits over 0 to 6400 m), smoothed with a Gaussian of sigma 1.5 source pixels against the
  25 m steps, then differenced at source resolution on a sphere of radius 6371 km. The east-west difference
  spans round(1 / cos(latitude)) columns, capped at 1350, so its ground distance stays near the north-south
  one towards the poles. Normals over water are flat. The source's last column (179.99° E) has dropouts near
  85° S; the tool replaces that column with the mean of its two neighbours.

The water mask comes from Natural Earth 10m vectors rather than from the rasters: land and Antarctic ice
shelves are land, and lakes classed Lake or Reservoir with scale rank 5 or lower are water (the Great Lakes,
Victoria, Baikal, Ladoga and the like). The Caspian Sea is water. GEBCO's 8-bit bathymetry saturates on the
continental shelves and its elevation reads 0 on lowlands, so neither raster separates land from sea.

### bathymetry

255 minus the GEBCO 2008 bathymetry byte, times the water mask: 0 on land and the shallowest shelves, rising
with depth to 255 in the deepest trenches. NASA does not state the depth scale of this 8-bit source, so treat
the value as relative depth for shallow-water colouring.

## Sources

| Source | URL | SHA-256 |
| --- | --- | --- |
| Blue Marble tiles, level 21600 | the `earth-tiles` pack in [`packs.json`](packs.json) | 1aa87901cd91263195bf5d8dcdd42ee9813286627b2b78401ad9d752dac83d88 (all 288 tiles in row, column order) |
| Black Marble 2016, 3 km | https://assets.science.nasa.gov/content/dam/science/esd/eo/images/imagerecords/144000/144898/BlackMarble_2016_3km.jpg | 230aac448ae68c358be433dd518888cccb3a85ccf66f7b44326441c324ad6725 |
| Blue Marble clouds, 8192 | https://web.archive.org/web/20140709060859id_/http://eoimages.gsfc.nasa.gov/images/imagerecords/57000/57747/cloud_combined_8192.tif | d137775d8966ab8d443fd5126dc6e7ad72072bc1ed50555c5818d221735daf0f |
| GEBCO 2008 elevation | https://assets.science.nasa.gov/content/dam/science/esd/eo/images/bmng/topography/gebco_08_rev_elev_21600x10800.tif | d74416ee4de4b9b2cbc20f25f8975e213a4148f6810d1d60e104a4ed6150dbcf |
| GEBCO 2008 bathymetry | https://assets.science.nasa.gov/content/dam/science/esd/eo/images/bmng/bathymetry/gebco_08_rev_bath_21600x10800.tif | 4a860410b3d842969d4a8210f38adac847ac9ae233c69db4b810deed66b26ed2 |
| Natural Earth 10m land | https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_land.geojson | 1ac90796408bc6ad6911d69448485d3c4dbf2190370080368a09976e1c9f7416 |
| Natural Earth 10m ice shelves | https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_antarctic_ice_shelves_polys.geojson | 8f9bf62368695f5664b5fcd9bc0e2baea66da295aea014ce0e9cf510f209898d |
| Natural Earth 10m lakes | https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_lakes.geojson | 2d036f53dedec578001c5c30c2959ee7d4eebc1306900fa4367c49929ec8f2d9 |

The cloud layer comes from the Internet Archive's copy of NASA Earth Observatory record 57747: the original
host, eoimages.gsfc.nasa.gov, does not answer, and NASA's current asset host serves only the 2048-pixel version.

## Streamed tiles

The [map](../atlas/README.md) and the [Earth](../planet/README.md) stream a tile pyramid from `cache/earth-tiles`, through
[`zenith-stream`](../stream/README.md).

The pyramid has four levels named by width, 10800, 21600, 43200 and 86400 pixels, each twice as wide as it is
tall, in sRGB WebP tiles of 900 px named `<level>/<row>-<column>.webp`. The coarsest level is 12 by 6 tiles and
each level doubles both counts, 6,120 tiles (about 219 MB) in all.

### Compressed pages

`zenith-bake pages` converts a block of tiles into the virtual texture's page layout in three GPU block
formats, so they can be measured against the WebP tiles:

```sh
cd bake && cargo run --release -- pages 86400 10 48 4 4
```

The arguments are the level width, the first row and column, and the number of rows and columns; with none
it bakes that block, 16 tiles over Normandy and the Paris basin. Each page is 908 px: the 900 px tile with a
4 px border taken from its neighbours (wrapping at the antimeridian, clamping at the poles), and two further
levels averaged in linear light, the same layout `zenith-stream` builds at run time. Pages are written as KTX2
with each level compressed by zstd (level 19) to `cache/earth-ktx2/<codec>/<level>/<row>-<column>.ktx2`:

| Codec | Encoder | KTX2 format |
| --- | --- | --- |
| `bc7` | `intel_tex_2`, opaque slow settings | `BC7_SRGB_BLOCK` |
| `astc` | `astcenc` 5.7.1 (`-cs`, 4x4, `-medium`), read from `.tools/bin/astcenc` | `ASTC_4x4_SRGB_BLOCK` |
| `etc2` | etcpak through `ctt-etcpak` | `ETC2_R8G8B8_SRGB_BLOCK` |

`astcenc` comes from the `ARM-software/astc-encoder` release `astcenc-5.7.1-macos-universal.zip` (SHA-256
cb2dd75e33fcc12ebaae9e2230649e30da10c152b029a6d2f3440f6d45ed5c45); [`tools/bootstrap.ts`](../tools/bootstrap.ts)
fetches it, checks it and installs it. The run decodes every page again to measure its error against the WebP
pixels, checks each file parses and round-trips, and writes `manifest.json` (bytes and error by codec) and
`compare.png` (the centre of the first page: source, BC7, ASTC, ETC2) beside the codec folders.

## Check image

Each run also writes `check.png` in `earth`, four panels drawn from the `2k` files: top left, day lit by a
sun over 20° E, 15° N with relief shading, tinted water, clouds and city lights on the night side; top right,
day with the water mask's coastline in red; bottom left, the normal map lit from the upper left over a blue
water mask; bottom right, night with the coastline in cyan.
