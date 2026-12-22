# Quality

Zenith runs on a phone and on a workstation. Every scene can draw at five levels, and a governor picks between them while the
scene runs. It lowers effects a reader will not miss before it lowers resolution, and it raises them when there is room.

## The levels

`full`, `high`, `medium`, `low` and `minimum`. A scene decides what each one means. The magazine keeps its text sharp at
every level and gives up reflections instead; the planet lowers its resolution and lets anti-aliasing rebuild the detail.

A scene that says nothing gets lower resolution at each step: 1, 0.85, 0.75, 0.6 and 0.5 of the full size.

Hold a level to see it:

```sh
cargo run --release -p zenith-shot -- --scene planet --quality low --out low.png
```

In a page, `engine.set_quality("low")` holds one and `engine.set_quality("auto")` hands control back.

## The governor

The budget for a frame is three quarters of the time the display allows: 6.2 ms at 120 Hz, 12.5 ms at 60 Hz. The rest is
left to the browser or the window system.

**It goes down one level when** the median GPU time of the last 30 frames is over the budget, or when 5 refreshes are missed
within a second while the GPU is busy.

**It goes up one level when** two seconds pass without pressure and the next level is expected to fit in 90% of the budget. It
knows what each step costs, because it measures the cost whenever it crosses one.

**It does not flicker.** A rise that is undone within 5 seconds blocks that level for 20 seconds, then 40, up to 4 minutes.

Some details make this work on real machines:

- It learns the refresh rate from the frames themselves. A faster rate is believed at once. A slower one is believed after
  10 seconds, and only while the GPU has time to spare, so frames that a busy GPU delays are not mistaken for a slow display.
- It ignores the first 10 frames after a start or a pause and the first 300 ms at a new level.
- A gap of more than 250 ms is a pause, not a missed frame.
- Browsers without GPU timing are judged by missed refreshes alone, and probe upward every 10 seconds.
- Changing the level keeps the history that anti-aliasing and exposure rely on, so nothing flashes.

## The first level

| Graphics card | Starts at |
| --- | --- |
| Apple, or a separate card | `full` |
| Built into the processor | `medium` |
| Software | `minimum` |
| Unknown, in a browser | One level below what its limits suggest |

A canvas larger than 4K starts one level lower, unless it starts at `full`.

## Taking part

Implement `Scene::set_quality` to decide what a level means. It returns a `Recipe`: the render scale, and the fewest
pixels the scene accepts for each CSS pixel. A scene with text sets that floor.

Two answers save work:

- `Scene::at_rest`: nothing is moving. The frame is drawn at full resolution, whatever the level.
- `Scene::settled`: nothing on screen will change. A page can stop drawing until something does.

`scene::Stillness` counts still frames for both. A new render scale restarts `settled` and leaves `at_rest` alone: a rest is
what raises the scale to full, so a rest that this ended would begin again on every frame and the scene would never settle.
