# Library

A row of bound books standing on the page. The scene is named `library`.

![A row of cloth and leather books](../docs/media/library.webp)

It is a puppet. The host binds the pictures of each case, then sends every book's pose on each frame; the scene knows nothing
of the row, the springs that move it or the reader's hand. In the [demo](https://heydaytime.github.io/zenith/#library) that host is
[`site/shows/library.ts`](../site/shows/library.ts).

## The picture

- A book is a real hardback: two boards and a spine round or square, a hinge, a lip past the pages, lining, sewn head
  and tail bands and cut edges. Seven materials weave their own relief and gloss: linen, buckram, canvas, leather, paper, and
  matte and gloss laminate. A relief print adds foil, height and shine to the case.
- The canvas is transparent. The books cast one soft shadow on the page they stand on, and the page's own light, `day`,
  sets the studio they are lit in.
- One unit is the height of a book, and a board is 0.8 of it. The middle of the row lies where the host puts it, in CSS pixels.

## Commands

| Command | Arguments |
| --- | --- |
| `stage` | the view's width and height, the height of a book, the distance of the eye, the middle's x and y, all in CSS pixels, then the light of the page and the strength of the floor's shadow, 0 to 1 |
| `volumes` | at most 64 rows of `VOLUME_VALUES` numbers |

A row of `volumes` holds, in order:

| Numbers | Meaning |
| --- | --- |
| 1 | The case, 0 to 47, whose prints it wears |
| 6 | Its place: x, y, z, then yaw, pitch and roll |
| 2 | Its size, then the stretch of its boards (0.5 to 2), which takes it to the shape of a page |
| 2 | Its thickness, 0.04 to 0.4, then 1 for a round back |
| 2 | Its material, 0 to 6, then 1 for gilt edges |
| 3 | How far its spine and its boards have faded in, then its light |
| 15 | Linear colours: the cloth, the lining, the two threads and the edges |

A wrong count or a number out of range fails the whole command with `ZenithError::BadCommand` and leaves the last books in
place.

## Prints

Slots 0 to 287 are six to a case: the colours and the relief of its front, its spine and its back. A relief print's channels
are foil, height and gloss. A case without its prints stands in bare cloth.

## Cost

At 1440×900 and 2 pixels per CSS pixel, a moving frame of a full row takes 5.2 ms of GPU time at the median and 6.6 ms at
the 95th percentile on an Apple M5 Max. The row draws nothing while it stands still: `Scene::at_rest` is true 2 frames after the last change and `Scene::settled` 12 frames
after it.
