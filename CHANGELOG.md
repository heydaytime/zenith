# Changelog

## Next

- Blend a mesh between shapes. `PbrScene::add_morph` takes the shapes and `set_morph` their weights, on the graphics card, alone or
  under a skeleton. `zenith-gltf` reads morph targets and the clips that move them. Room for the result comes out of
  `PbrConfig::max_skinned_vertices`.
- Tint a scene through a sheet. Set `Glass::blended` for a film of water, a coloured window or a hologram. It is drawn over what is
  behind it, in any order, and throws a coloured shadow when traced.
- Make glass. Set `MaterialDesc::glass` for a solid that bends light and takes its colour from its depth, or a thin pane, clear or
  frosted. In a traced scene it shows what is behind it and throws a coloured shadow. In the browser it shows the surroundings
  alone. `zenith-gltf` reads it from a model.
- Trace soft shadows, reflections and bounced light in hardware.
  Open a device with `Gpu::request_traced` and set `PbrConfig::trace`. Every light then casts a soft shadow, polished surfaces
  reflect what is outside the picture, and light bounces between surfaces. `PbrScene::tracing` has the settings. It needs a
  graphics card with ray tracing, and a program of your own: browsers cannot do it.
- Play a model's animations. `zenith-gltf` reads skins and clips, and `PbrScene` bends the mesh on the graphics card, with the
  motion of every vertex for blur and anti-aliasing.
- Write a surface of your own in WGSL. `PbrScene::add_program` runs it before the light, and `MaterialDesc::rows` gives it numbers.
  Materials also gain a clear coat and a dithered opacity, and `PbrScene::set_material` changes one while the scene runs.
  In a traced scene the program runs where a ray lands too, so reflections and bounced light show the same surface. One that reads
  its material's pictures is left out there.
- Move a surface with WGSL of your own, for waves and cloth. `PbrScene::add_bend` takes the height at a point, `add_bent_mesh` copies
  a mesh to move and `set_bend_rows` gives it numbers. Its normals, shadows and motion follow, and `rest_position` in a surface
  program is the point before it moved.
- Match a material to one from a film renderer. `MaterialDesc` has the `reflectance` of a bare surface, the `coat_ior` and
  `coat_darkening` of a clear coat, and `vertex_colors`, which turns a mesh's own colours off. `Facing::Normals` lights a mesh whose
  triangles are wound the wrong way round. `zenith-gltf` reads the coat and the reflectance from a model.
- A traced surface no longer returns more light than it receives. Its own colour gives up what its shine reflects, so a matte
  surface is about 1% darker and a shiny one a little more.
- Mirror a model. Put its instances with a negative scale in a batch of their own and call `PbrScene::set_batch_mirrored`, so its
  near side is drawn and not its inside.
- Put a plain colour behind a scene and keep its light. Set `EnvironmentLighting::backdrop`.
- Average frames into one picture with `zenith_post::Accumulate`, for film quality.
- Light a scene with panels, discs, spots and glowing balls. `PbrScene::lamps` takes up to 64, and each shows its own shape in a
  glossy surface unless you turn `Lamp::highlights` off.
  They work in the browser too, where they cast no shadow.
- Export films faster: draw the next frame while the last reads back.
  `Headless::reel` holds the frames in flight, `record` draws one and hands you finished pictures in order, and `finish` gives you
  the rest.
- Reflections on polished surfaces agree more closely across GPUs.
  The Forge floor keeps finer slopes. For a shader of your own, use `linear_clamp` and `linear_repeat` for
  explicit mip levels and `anisotropic_clamp` for textures viewed at an angle.
- The Lab keeps its ambient light on Vulkan with occlusion off.
- WebP tiles decode faster on the desktop and on phones. Native builds use a C compiler to build the bundled libwebp.
- Your pages' types are checked in about half the time. `tools/build.ts` and
  `bun run typecheck` use `tsrs` in place of `tsc`.
- `free()` gives a scene's GPU memory back at once. A page that opened scenes one after another used to hold every one of them
  until the browser collected it.
- The paper scene has a lamp you can move. `lamp` lights its sheets from a point, and a surface map gives a sheet relief and shine.
  The scene now holds 256 layers. A row of `sheets` has two more numbers: how far it lights itself and how much of its surface shows.
  A sheet can also blend as an overlay.
- A sharper picture below full resolution, in motion and at rest. Anti-aliasing now gathers detail finer than the pixels it is
  given and keeps thin lines, and its pass costs less GPU time. Call `texture_footprint()` in a shader of your own to give its
  textures the same detail. `TaaSettings::moving_history_frames` is 4 by default, down from 6.
- Ambient occlusion and the rest of the camera effects cost less GPU time. Occlusion over a wide radius gains most. A lit pass
  that upsamples the occlusion itself saves a whole pass: call `Gtao::add_half` and put `AO_READ` in its shader.
  `AoComposite::add` takes the `HalfAo` that `Gtao::add_half` returns.
- What moves with a turning camera stays sharp. A velocity of exactly zero used to be read as no velocity at all, so
  anti-aliasing and motion blur smeared whatever kept pace with the view. Motion blur of a turning camera costs a little
  over half as much.
- The post stack takes a picture that is already upscaled. Call `PostStack::upscaled()`, and depth of field, motion blur and
  sharpening work at the output's resolution.
- Draw with a device you opened yourself. `Gpu::of` wraps it with the features you asked for, and `Headless::of` draws with it.
- Film the planet from any camera, one frame at a time. `PlanetScene::camera_mut` gives you its `GlobeCamera`, and `jump` puts it at
  a pose.
- `zenith-fidelity` measures how close anti-aliasing and upscaling come to a supersampled picture.
- Your own crate can bring its scene to the browser and command line. `zenith_scenes::add` names it, `tools/build.ts --manifest`
  builds it for a page and `zenith_shot::main` photographs it.
- `tools/build.ts` always holds the scenes you ask for. After a build with other `--features` it could hand back that one.
- Contact shadows are right at every viewing angle when a scene gives its own normals. `Gtao` takes them in view space.
- The library and paper scenes come to rest at every quality level. Below `full` they went on drawing while nothing moved.
  `scene::Stillness` counts the still frames for a scene of your own.
- `Engine.update_print` repaints part of a print. It now takes `left` and `top`, where the canvas goes; pass 0 and 0 for a
  canvas that covers the whole print.
- Changing the render scale no longer piles up GPU memory. A graph keeps every target whose size is unchanged and frees the
  ones it replaces at once. A browser used to hold them until its next garbage collection, which could exhaust a phone.
- Motion is even in browsers that round their clocks, such as Safari. Each frame's time follows the display's own beat instead
  of a timestamp rounded to a whole millisecond. `FrameClock::tick_paced` takes the time between two refreshes.
- Phones hold a better picture at a steady rate. A level is lowered when refreshes are missed or about to be, never because a GPU
  that slows its own clock looks busy. A scene that starts far too heavy is lowered too; its frames used to pass for pauses.
- `shader::check_wgsl` refuses a shader that copies a whole struct with a `vec3f` in it out of a storage buffer and passes the copy on.
  Phones with an Adreno 8 graphics chip scramble every member after the first. Build the copy member by member instead.
- `Engine.compiled` says how much of a scene's shaders have compiled. It goes from 0 to 1, for a progress bar: a first visit on
  an old iPhone takes half a minute.
- A lost graphics device is reported as one. It used to surface as a failed timing readback.

## 0.1.0

The first release.

- **Scenes:** Earth, pottery, magazine, library, galaxy, water, map and paper.
- **Engine:** a render graph with automatic memory sharing, physically based light, camera effects, compute particles, streamed
  textures larger than memory, glTF models and a governor that holds the frame rate.
- **Where it runs:** macOS, Linux and Windows through wgpu, and any browser with WebGPU.
- **Guides:** getting started, how it works, making a scene, the browser, quality and testing.
