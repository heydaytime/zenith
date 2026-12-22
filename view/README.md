# zenith-view

A window for any scene. As a program it shows the scenes that come with Zenith; as a library it shows yours.

```sh
cargo run --release -p zenith-view -- pottery
```

[Getting started](../docs/getting-started.md#in-a-window) lists the keys and flags.

## Your scene in a window

```rust file=view/examples/hello.rs
fn main() -> Result<(), ViewError> {
    zenith_view::show("hello", |init| Ok(Hello::new(init)))
}
```

`zenith_view::show` takes a title and a function that makes the scene. `zenith_view::run` takes a `View`, which adds a size, a list
of scenes to switch between and commands to send at the start.

The window handles the mouse, touch, the trackpad and the keyboard, and follows the display's scale. The
[quality governor](../docs/quality.md) runs, and the title bar shows the frame rate and the GPU time.
