# zenith-gltf

Loads a glTF 2.0 model, `.gltf` or `.glb`, into a [`PbrScene`](../pbr/README.md).

## Use

Open a model of your own:

```sh
cargo run --release -p zenith-view --example model -- chair.glb
```

That is [`view/examples/model.rs`](../view/examples/model.rs), about 150 lines. `ModelLoad::start` begins, and `ModelLoad::poll` moves it
along on each frame without blocking. When it answers with a `Model`, place it:

```rust file=view/examples/model.rs
if let Some(model) = self.load.poll(cx.gpu, cx.assets, &mut self.pbr)? {
    let fit = Affine3A::from_scale(Vec3::splat(1.0 / model.bounds.radius))
        * Affine3A::from_translation(-model.bounds.center);
    model.spawn(&mut self.pbr, fit, 0, true)?;
    self.model = Some(model);
}
```

The model shows at once in its plain colours, and its textures appear as they land. `Model::textures_loading` counts those still
on the way, and `Model::check` returns the first that failed. `Model::bounds` helps to scale and centre it.

The number given to `Model::spawn` is a group. `PbrScene::set_group` moves everything in it together.

## Play a clip

`Model::clips` holds the animations, `Model::nodes` the tree they move and `Model::skins` what each joint pulls on. On each frame:

1. Start from `Pose::rest`, and let `ClipData::apply` write a moment of the clip over it.
2. `Pose::places` gives the place of every node.
3. Multiply each joint's place by its inverse bind matrix, and hand the result to `PbrScene::set_joints`.
4. `Pose::weights` has the morph weights of every node. Hand them to `PbrScene::set_morph`.

## What it reads

| Reads | Ignores |
| --- | --- |
| Meshes, with normals and tangents made where missing | |
| Skins, morph targets and animation clips, by name | |
| The node tree, flattened into places | Cameras and lights |
| Metal and rough materials with all five textures, and the strength of a glow | Other material extensions |
| Cut-out, see-through and two-sided materials | |
| A clear coat, and glass with its refraction, thickness and the colour of its depth | |
| Buffers and pictures in the file, beside it, or as data URIs | |

Blended transparency becomes `AlphaMode::Dithered`. A file that cannot be read fails with a `GltfError` that names the file and the part.
