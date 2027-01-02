# Contributing

Bug reports, pictures of what went wrong and pull requests are all welcome. For a bug, include the scene, your graphics card
and operating system, and what `cargo run --release -p zenith-shot -- --scene NAME` prints.

## Before you open a pull request

Run [the checks](docs/testing.md). A change to what a scene draws comes with its new reference picture. The
[changelog](CHANGELOG.md) credits you.

## The rules

Most of these are enforced by the compiler or a check.

- **No `unsafe`.** Every crate forbids it, except for one line in `tools/rays`: wgpu asks for it before it traces rays.
- **No panics.** `unwrap`, `expect` and `panic!` are allowed only in tests. An error is a type that says what went wrong.
- **Nothing per frame that can be done once.** Pipelines, bindings and buffers are made when a scene starts or in
  `Pass::resize`. Uniforms are written with `queue.write_buffer`. A running scene allocates nothing.
- **No comments.** Say it with a name, a type or a test. A shader may state a fact that a graphics card or a browser forces on it.
- **Small files.** At most 1,500 lines of Rust or 800 of TypeScript.
- **Strict TypeScript.** No `any`, no casts, no `!`.
- **Shaders run in both worlds.** They pass naga in the tests and Tint in Chrome.

## Writing a page

- Pictures come from the engine. Add one to [`docs/media/pictures.json`](docs/media/pictures.json) and run
  `bun tools/pictures.ts NAME`.
- The moving picture on the front page and each release's video come from `bun tools/film.ts`, which films the clips in
  [`docs/media/film.json`](docs/media/film.json).
- Code is copied from a real file, and its fence names it: `rust file=pool/src/lib.rs`. `bun run docs` fails when the file
  changes and the page does not.
- Speeds come from `bun tools/speed.ts`.
