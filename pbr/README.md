# zenith-pbr

Physically based light: materials that follow metalness and roughness, a room or a sky that lights them from every side, a
sun with soft shadows, and up to a thousand point lights.

![Stoneware jars and a celadon bowl, lit by a window](../docs/media/pottery-jars.webp)

The [pottery](../pottery/README.md) is a small scene to read alongside this page.

## Use

Make a `PbrScene`, give it a sun and a surrounding, and add its passes to a graph:

```rust file=pottery/src/lib.rs
let (passes, _) = add_passes(&mut graph, init.gpu, &studio.pbr, Some(occlusion), false);
```

An object is a mesh, a material and a batch that places it. One batch draws any number of copies:

```rust file=pottery/src/table.rs
fn place(
    gpu: &Gpu,
    scene: &mut PbrScene,
    mesh: &MeshData,
    material: MaterialDesc,
    at: &[Affine3A],
) -> Result<(), PbrError> {
    let mesh = scene.add_mesh(gpu, mesh)?;
    let material = scene.add_material(gpu, material)?;
    let batch = scene.add_batch(mesh, material, at.len() as u32, true)?;
    for transform in at {
        scene.push_instance(batch, &Instance::new(*transform))?;
    }
    Ok(())
}
```

Call `PbrScene::prepare` before `Graph::render` on every frame. It decides what the camera and each shadow map can see and uploads
what moved.

## Light from all around

An environment is a picture of everything around the scene. It lights matte surfaces, and shiny ones reflect it.

- `PbrScene::load_environment` reads a Radiance `.hdr` file, a few rows per frame.
- `PbrScene::set_environment` takes an `HdrImage`. `HdrImage::paint` makes one from a function of direction, which is how the
  pottery gets its room and window with no file at all.

It is turned into light on the GPU, once for each picture: a mirror image, blurrier copies for rougher surfaces, and nine
numbers for the matte ones.

## What it does

| Part | How |
| --- | --- |
| Materials | `MaterialDesc`: colour, metalness, roughness, glow, with a texture for each. Cut-out and two-sided surfaces |
| Programs | `PbrScene::add_program` takes WGSL that changes a surface before it is lit: its colour, normal, roughness or glow |
| Coat | A clear layer over any material, with a roughness of its own |
| Glass | `MaterialDesc::glass`: a solid that bends light and colours it with depth, or a thin pane |
| Opacity | `AlphaMode::Dithered` covers a share of the pixels. Averaged over frames it reads as see-through, in any order |
| Skins | Posed on the graphics card: `add_skin`, `add_joints`, `add_skinned_mesh`, then `set_joints` on each frame |
| Morphs | Shapes a mesh blends between: `add_morph`, `add_morphed_mesh`, then `set_morph`. Only vertices that move take memory. `add_skinned_morph` bends the result with a skeleton |
| Copies | One draw for a batch. Each copy has its own place, colour, metalness and roughness. 32,768 by default |
| Sun | Four shadow maps, each covering more ground than the last and moving in whole pixels, so shadows do not crawl. Edges soften with `ShadowSettings::softness` |
| Point lights | The view is cut into 16 × 9 × 24 cells and each keeps a list of the lights that reach it. A pixel reads only its own cell. 1,024 by default |
| Lamps | Up to 64 rectangles, discs and spots in `PbrScene::lamps`. A glossy surface shows the shape of each |
| Occlusion | From [`post`](../post/README.md), applied to the light from around, where it belongs |
| Reflections | Traced on screen at half resolution and blended over the environment's |
| Fog | Thicker near the ground, and brighter toward the sun |

## Lamps

A lamp shines along its own -Z, and `Lamp::new` aims it for you. Its `light` is the radiance of a rectangle or a disc, and the
radiant intensity of a spot. A one-sided panel that gives off `P` watts has a radiance of `P / (π × area)`.

Lamps are plain data. Move, turn or dim one between frames and nothing is allocated. They cast shadows when the scene is traced.

## Glass

Set `MaterialDesc::glass`. `Glass::ior` is how strongly it bends light: 1.5 for window glass, 1.33 for water, 2.4 for diamond.
White light that has gone `color_depth` units through it is `depth_color`, so a thick piece is darker than a thin one. Close the
mesh, with its faces outward. For a sheet such as a window, set `thickness` to 0 and one layer of triangles is enough.
`MaterialDesc::roughness` frosts it, and a base colour stains its surface.

Set `Glass::blended` for a sheet that tints what is behind it: a film of water, a coloured window, a hologram. Draw a picture on it
with its base colour and alpha. It is drawn over the finished scene, so it costs less than glass that bends light and sheets can
cross in any order, but it does not frost or blur. `depth_color` is then its tint, whatever its thickness.

Traced, glass shows what is really behind it and inside it, and its shadow takes its colour. It does not focus light into bright
patterns. Without tracing it shows only the environment and casts no shadow.

## Ray tracing

On a graphics card that traces rays, `Gpu::request_traced` opens a device for it and `PbrConfig::trace` turns it on. The sun,
lamps and point lights cast soft shadows. Without occlusion in `add_passes` the scene also gets reflections of what is outside
the picture, and light that bounces once between surfaces.

Each frame takes one ray for the sun and each lamp, one for all the point lights together, and a quarter of one for the bounce.
That leaves a fine grain, so average frames: with temporal anti-aliasing, or with `Accumulate` for a film.
`PbrScene::tracing` has the size of the sun, the limit on bright specks and the roughest surface that gets its own reflection.

Here is how the [test of it](../tools/rays/src/lib.rs) opens the device. wgpu asks for the one unsafe line:

```rust file=tools/rays/src/lib.rs
fn open_traced() -> Result<Gpu, GpuError> {
    #[expect(unsafe_code, reason = "wgpu asks for this before it traces rays")]
    let experimental = unsafe { wgpu::ExperimentalFeatures::enabled() };
    pollster::block_on(Gpu::request_traced(
        Gpu::native_instance(),
        None,
        experimental,
    ))
}
```

`cargo run --release -p zenith-rays -- FOLDER` draws one room with and without rays and prints the time of each.

`PbrConfig` sets the limits, and the memory is allocated once. Past a limit, `PbrError` says which.

`add_passes` also gives the depth, the normals and the motion of every pixel in `PbrPasses::targets`, which
[`PostStack`](../post/README.md) takes as they are.
