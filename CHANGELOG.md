# Changelog

## Next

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
- A lost graphics device is reported as one. It used to surface as a failed timing readback.

## 0.1.0

The first release.

- **Scenes:** Earth, pottery, magazine, library, galaxy, water, map and paper.
- **Engine:** a render graph with automatic memory sharing, physically based light, camera effects, compute particles, streamed
  textures larger than memory, glTF models and a governor that holds the frame rate.
- **Where it runs:** macOS, Linux and Windows through wgpu, and any browser with WebGPU.
- **Guides:** getting started, how it works, making a scene, the browser, quality and testing.
