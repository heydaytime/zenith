# Make your own scene

This guide builds two scenes. The first is a sky drawn by one shader, about a hundred lines with its test. The second is
the pool of water on the front page: a simulation, a surface you can touch and the light it throws on the tiles.

## A sky

![The sky drawn by hello.rs](../view/tests/golden/hello.png)

Run it first. The file is [`view/examples/hello.rs`](../view/examples/hello.rs).

```sh
cargo run --release -p zenith-view --example hello
```

### 1. The shader

Zenith shaders are [WGSL](https://www.w3.org/TR/WGSL/). This one runs once for every pixel:

```rust file=view/examples/hello.rs
@fragment
fn dawn(in: FullscreenOut) -> @location(0) vec4f {
    let drift = 0.04 * sin(frame.time.x * 0.5 + in.uv.x * 3.0);
    let height = clamp(1.0 - in.uv.y + drift, 0.0, 1.0);
    let ground = vec3f(0.98, 0.72, 0.50);
    let sky = vec3f(0.24, 0.42, 0.66);
    return vec4f(mix(ground, sky, smoothstep(0.05, 0.95, height)), 1.0);
}
```

`FullscreenOut` and `frame` come from the engine. `in.uv` runs from 0 to 1 across the picture, and `frame.time.x` is the
time in seconds. The code adds them by joining named pieces:

```rust file=view/examples/hello.rs
let module = shader::module(
    init.gpu,
    "dawn",
    &[shader::GLOBALS, shader::FULLSCREEN, DAWN],
);
```

| Piece | Gives a shader |
| --- | --- |
| `GLOBALS` | `frame`: the camera, the time and the size of the picture, and three samplers |
| `FULLSCREEN` | One triangle that covers the screen, and `FullscreenOut` |
| `MATH` | Constants, random numbers, noise |
| `COLOR` | Conversions between colour spaces |

### 2. The pass

A pass is one step of drawing. It has a name, says what it writes, and draws:

```rust file=view/examples/hello.rs
impl Pass<()> for DawnPass {
    fn name(&self) -> &'static str {
        "dawn"
    }

    fn declare(&self, io: &mut PassIo) {
        io.output(ColorLoad::Clear(wgpu::Color::BLACK));
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, _world: &()) -> Result<(), PassError> {
        let raster = cx.raster()?;
        raster.set_pipeline(self.pipeline.get()?);
        raster.fullscreen();
        Ok(())
    }
}
```

`io.output` means the pass draws on the finished picture. The `()` is the pass's *world*, the data the scene shares with
its passes. This scene shares nothing.

### 3. The scene

The scene owns a graph with the pass in it, and a camera:

```rust file=view/examples/hello.rs
impl Scene for Hello {
    fn name(&self) -> &'static str {
        "hello"
    }

    fn update(&mut self, _cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let (time, scale) = (cx.time, cx.render_scale);
        self.graph.render(cx, &(), |extent| {
            self.history.uniform(&self.camera, extent, time, scale)
        })?;
        Ok(())
    }
}
```

### 4. The window

```rust file=view/examples/hello.rs
fn main() -> Result<(), ViewError> {
    zenith_view::show("hello", |init| Ok(Hello::new(init)))
}
```

Change a colour and run it again.

## Water

![Sunlight through water onto pool tiles](media/pool.webp)

The pool is [`pool/src/lib.rs`](../pool/src/lib.rs) and [`pool/src/pool.wgsl`](../pool/src/pool.wgsl), about 340 lines in
all. It adds three things to the sky: a texture that remembers, a world, and input.

```sh
cargo run --release -p zenith-view -- pool
```

### 1. A texture that remembers

The water is a grid of 256 by 144 points. Each holds a height and a speed. To move the water, a pass reads the last
frame's grid and writes this frame's, which is what `Graph::history` is for:

```rust file=pool/src/lib.rs
let mut graph = Graph::new(init.gpu, init.output_format);
let water = graph.history(TargetDesc::new("water", HEIGHT_AND_SPEED, GRID));
graph.add_pass(WaterPass::new(
    init,
    "move_water",
    water.previous,
    Some(water.current),
));
graph.add_pass(WaterPass::new(init, "light_pool", water.current, None));
```

`move_water` reads `previous` and writes `current`. `light_pool` reads `current` and, having no target of its own, draws the
picture. The graph swaps the two textures after every frame.

### 2. Moving it

Water that is lower than its neighbours is pushed up, and water that is higher is pulled down. That difference is `curve`:

```wgsl file=pool/src/pool.wgsl
let here = water(in.uv, 0.0, 0.0);
let sides = water(in.uv, -1.0, 0.0).x + water(in.uv, 1.0, 0.0).x
    + water(in.uv, 0.0, -1.0).x + water(in.uv, 0.0, 1.0).x;
let corners = water(in.uv, -1.0, -1.0).x + water(in.uv, 1.0, -1.0).x
    + water(in.uv, -1.0, 1.0).x + water(in.uv, 1.0, 1.0).x;
let cells = f32(textureDimensions(pool).y);
let curve = (4.0 * sides + corners - 20.0 * here.x) / 6.0 * cells * cells;
```

The speed follows the curve, gains what the finger adds and loses a little to friction. The height follows the speed:

```wgsl file=pool/src/pool.wgsl
let dt = min(frame.time.y, 1.0 / 60.0);
let speed = (here.y + WAVE_SPEED * WAVE_SPEED * curve * dt + push) * exp(-DAMPING * dt);
return vec4f(here.x + speed * dt, speed, 0.0, 1.0);
```

### 3. A finger

The world of this scene is one touch: where, how wide and how hard.

```rust file=pool/src/lib.rs
struct Touch {
    at: [f32; 2],
    radius: f32,
    push: f32,
}
```

`update` fills it in from the first pointer that is down, or drops some rain when it is time:

```rust file=pool/src/lib.rs
fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
    let finger = cx
        .input
        .active_pointers()
        .next()
        .map(|pointer| pointer.position);
    let due = self.rain > 0.0 && cx.time.seconds >= self.next_drop;
    self.touch = match finger {
        Some(position) => Touch {
            at: (position / cx.output_extent.as_vec2().max(Vec2::ONE)).to_array(),
            radius: 0.03,
            push: 0.12,
        },
        None if due => self.raindrop(cx.time.seconds),
        None => Touch::default(),
    };
    Ok(())
}
```

Every pass receives the world as it draws and uploads it to a buffer made at the start:

```rust file=pool/src/lib.rs
fn execute(&mut self, cx: &mut PassCx<'_>, touch: &Touch) -> Result<(), PassError> {
    cx.gpu
        .queue
        .write_buffer(&self.touch, 0, bytemuck::bytes_of(touch));
    let Some(groups) = &self.groups else {
        return Err(cx.fail("drawn before it was given a size"));
    };
    let group = groups.get(cx.targets);
    let raster = cx.raster()?;
    raster.set_pipeline(self.pipeline.get()?);
    raster.set_bind_group(1, group, &[]);
    raster.fullscreen();
    Ok(())
}
```

### 4. The light

Sunlight passing through a slope is bent. Where neighbouring rays are bent together the tiles are bright, and where they
are spread apart the tiles are dim. How much a small patch of light is stretched is one number, `spread`:

```wgsl file=pool/src/pool.wgsl
let slope = vec2f(right - left, below - above) * 0.5 * cells;
let bend = vec2f(left + right - 2.0 * here, above + below - 2.0 * here) * cells * cells * DEPTH;
let shear = 0.25 * twist * cells * cells * DEPTH;
let spread = (1.0 + bend.x) * (1.0 + bend.y) - shear * shear;
let light = min(1.0 / max(abs(spread), 0.05), 3.0);
```

`slope` also moves the tiles under the surface, which is why they ripple.

### 5. A command

A command lets a page, a script or a test change the scene. This one sets the seconds between drops:

```rust file=pool/src/lib.rs
fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
    match (command, arguments) {
        ("rain", [seconds]) if *seconds >= 0.0 => {
            self.rain = f64::from(*seconds);
            Ok(())
        }
        ("rain", _) => Err(ZenithError::BadCommand {
            command: command.to_owned(),
            expected: "the seconds between drops, or 0 for none",
        }),
        _ => Err(ZenithError::UnknownCommand {
            scene: Self::NAME,
            command: command.to_owned(),
        }),
    }
}
```

## Test it with a picture

A scene's test renders it with no window and compares the result with a picture stored beside the test:

```rust file=pool/tests/golden.rs
fn raindrops_cross_the_pool_and_bend_its_light() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let mut scene = PoolScene::new(&headless.init());
    let spec = RenderSpec::new(960, 540, 300, 1.0 / 60.0);
    let rendered = headless.render(&mut scene, &spec)?;
    assert_golden(&golden_dir(), "pool", &rendered.image, Tolerance::default())?;
    Ok(())
}
```

The first time, and whenever a change is meant, store the picture:

```sh
ZENITH_BLESS=1 cargo test --release -p zenith-pool
```

Then open it and look at it. [Testing and measuring](testing.md) covers the rest: allocations, speed and size.

## Add it to the engine

An example like `hello.rs` needs nothing else. To reach your scene from the window, the browser and the command line:

1. Make a crate beside the others, with `[lints] workspace = true`, and add it to `members` in `Cargo.toml`.
2. Add it to [`scenes/src/lib.rs`](../scenes/src/lib.rs): a Cargo feature, a name in `BUILT_IN`, a variant of `AnyScene` and a
   line in `create`.
3. Add the same feature to `shot/Cargo.toml`, `web/Cargo.toml` and `tools/bench/Cargo.toml`.

```sh
cargo run --release -p zenith-shot -- --scene pool --frames 300 --out pool.png
bun tools/build.ts --features pool --out dist-pool
```

## Keep it in a crate of your own

A scene can also stay outside the engine. Depend on `zenith-scenes` without its default features and give your scene a name:

```rust
pub fn open() {
    zenith_scenes::add("harbor", |init| Ok(Box::new(Harbor::new(init)?)));
}
```

Everything that makes a scene by its name can then make yours. For the command line, call `open()` and return
`zenith_shot::main()` from your own `main`. For the browser, see [your own crate in a page](browser.md#your-own-crate-in-a-page).

## Where to go from here

| You want | Use |
| --- | --- |
| Objects with materials, lit by a room and a sun | [`pbr`](../pbr/README.md); the [pottery](../pottery/README.md) is a scene of about 700 lines |
| A model from Blender | [`gltf`](../gltf/README.md) |
| Smoke, sparks, stars, snow | [`fx`](../fx/README.md) |
| A picture too big to load | [`stream`](../stream/README.md) |
| Depth of field, bloom, anti-aliasing | [`post`](../post/README.md) |
| To put it on a web page | [Zenith in a web page](browser.md) |
