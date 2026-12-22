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
| Copies | One draw for a batch. Each copy has its own place, colour, metalness and roughness. 32,768 by default |
| Sun | Four shadow maps, each covering more ground than the last and moving in whole pixels, so shadows do not crawl. Edges soften with `ShadowSettings::softness` |
| Point lights | The view is cut into 16 × 9 × 24 cells and each keeps a list of the lights that reach it. A pixel reads only its own cell. 1,024 by default |
| Occlusion | From [`post`](../post/README.md), applied to the light from around, where it belongs |
| Reflections | Traced on screen at half resolution and blended over the environment's |
| Fog | Thicker near the ground, and brighter toward the sun |

`PbrConfig` sets the limits, and the memory is allocated once. Past a limit, `PbrError` says which.

`add_passes` also gives the depth, the normals and the motion of every pixel in `PbrPasses::targets`, which
[`PostStack`](../post/README.md) takes as they are.
