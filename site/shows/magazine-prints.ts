import { surface } from "../show";

export const PAGE = [1536, 2048] as const;
export const SPINE_WIDTH = 168;

const PAPER = "#f3efe5";
const INK = "#1d1a16";
const QUIET = "#6b6257";
const ACCENT = "#9a3b26";
const DISPLAY = "'Didot', 'Bodoni 72', 'Playfair Display', Georgia, serif";
const TEXT = "'Iowan Old Style', Charter, Georgia, serif";
const LABEL = "'Avenir Next', 'Helvetica Neue', Arial, sans-serif";
const MARGIN = 128;
const GAP = 56;

const PICTURES = ["earth-dusk", "earth-sunrise", "earth-mediterranean", "map-nile", "galaxy", "pool"] as const;
type Picture = (typeof PICTURES)[number];
export type Pictures = ReadonlyMap<Picture, ImageBitmap>;

type Article = { kicker: string; headline: string; standfirst: string; picture: Picture; caption: string; body: string };
type Plate = { picture: Picture; caption: string };

const ARTICLES: readonly Article[] = [
  {
    kicker: "THE LONG VIEW",
    headline: "A planet in a single pass",
    standfirst: "There is no globe here. There is a rectangle, and an equation that knows where the Earth should be.",
    picture: "earth-mediterranean",
    caption: "The Mediterranean from 1,600 kilometres. The haze on the horizon is computed, not painted.",
    body: "Most globes are made of triangles, and up close the triangles show. This one is a sphere solved for every pixel, so its edge is as smooth from low orbit as it is from far away. Each pixel asks where its line of sight meets the ground, then reads the land, the sea, the clouds and the shadow the clouds throw. Around it sits the air. Sunlight is scattered on its way in and again on its way out, which is why the horizon is blue, why the evening is red, and why the night side keeps a thin line of light along its rim. The ground itself is a picture eighty-six thousand pixels wide. No graphics card could hold it, and none has to: only the pieces in view are fetched, at the detail the view can show, into a pool of memory that never grows. Turn quickly and you will see the coarse map first. A moment later the coastline sharpens, and stays.",
  },
  {
    kicker: "MOTION",
    headline: "Four million stars, none of them drawn",
    standfirst: "A galaxy that is simulated on every frame and never once touches the triangle pipeline.",
    picture: "galaxy",
    caption: "Gas and dust fall into soft layers. Distant stars stay sharp points.",
    body: "Every star in this galaxy has a place and a speed, and both change sixty times a second. The stars circle the core on a flat rotation curve while two arms of density turn more slowly beneath them. The arms are a traffic jam, not a structure: stars arrive, crowd together, and move on. Nothing is sent back to the processor. One program moves the stars, a second drops their light straight into memory, a third adds it up. A star that covers a single pixel is written into the sharp layer. A cloud that would cover hundreds goes into a smaller, softer one, and the layers are joined at the end. That is how the count can climb into the millions. Some of the particles are dark. They take light away, and that is what draws the lanes along the arms.",
  },
  {
    kicker: "CRAFT",
    headline: "How a page should bend",
    standfirst: "Paper curls one way at a time. Teaching a computer to respect that took more care than the lighting did.",
    picture: "earth-dusk",
    caption: "Africa at dusk, the same picture that is on the cover you just opened.",
    body: "Hold a sheet by its corner and it will curl, but it will not stretch. That single rule is most of what makes paper look like paper. Each leaf in this magazine bends around a cylinder, and the cylinder may tilt, so a corner can lift before the rest of the page follows. A leaf may never pass the one above it. The leaves have thickness, the covers are heavier than the pages, and the spine rolls as the weight moves from the right hand to the left. Then comes the light. One large lamp hangs over the table, and its shadows are sharp where a page touches its neighbour and soft where it stands away. Uncoated paper lets a little light through, so when a page turns you can see the ghost of what is printed on its other side. Drag a page slowly past the lamp and look for it.",
  },
  {
    kicker: "WATER",
    headline: "Sunlight at the bottom of a pool",
    standfirst: "Two numbers for every drop of water, and one observation about lenses.",
    picture: "pool",
    caption: "Bright lines are where the surface has gathered the light of its surroundings.",
    body: "The water is a grid. Each cell remembers how high it stands and how fast it is rising, and on every frame it is pulled toward the average of its neighbours. That is enough to make a ripple, and enough for two ripples to pass through one another unharmed. The light takes one more step. A curved surface is a lens, so a crest gathers the sunlight falling on it and a trough spreads it out. Measure how much a small patch of light has shrunk on its way to the floor and you know how bright the floor is there. Nothing else is needed for the net of bright lines that wanders over the tiles. This scene is the smallest in the engine, and the guide that comes with it builds the whole thing from an empty file.",
  },
];

const PLATES: readonly Plate[] = [
  { picture: "earth-sunrise", caption: "Sunrise from 430 kilometres. The blue band is the atmosphere, seen edge on." },
  { picture: "map-nile", caption: "The Nile, from an image 86,400 pixels wide." },
];

export async function loadPictures(root: string): Promise<Pictures> {
  return new Map(
    await Promise.all(
      PICTURES.map(async (name): Promise<[Picture, ImageBitmap]> => {
        const response = await fetch(`${root}${name}.webp`);
        if (!response.ok) {
          throw new Error(`${response.url} answered ${response.status}`);
        }
        return [name, await createImageBitmap(await response.blob())];
      }),
    ),
  );
}

function wrap(c: OffscreenCanvasRenderingContext2D, text: string, width: number): string[] {
  const lines: string[] = [];
  let line = "";
  for (const word of text.split(" ")) {
    const next = line === "" ? word : `${line} ${word}`;
    if (line !== "" && c.measureText(next).width > width) {
      lines.push(line);
      line = word;
    } else {
      line = next;
    }
  }
  lines.push(line);
  return lines;
}

function balanced(c: OffscreenCanvasRenderingContext2D, text: string, width: number): string[] {
  const loose = wrap(c, text, width);
  for (let narrower = width - 20; narrower > width / 2; narrower -= 20) {
    if (wrap(c, text, narrower).length > loose.length) {
      return wrap(c, text, narrower + 20);
    }
  }
  return loose;
}

function setLines(c: OffscreenCanvasRenderingContext2D, lines: readonly string[], x: number, y: number, leading: number): number {
  lines.forEach((line, index) => c.fillText(line, x, y + index * leading));
  return y + lines.length * leading;
}

function justify(c: OffscreenCanvasRenderingContext2D, line: string, x: number, y: number, width: number): void {
  const words = line.split(" ");
  const loose = width - words.reduce((sum, word) => sum + c.measureText(word).width, 0);
  const space = loose / Math.max(1, words.length - 1);
  let at = x;
  for (const word of words) {
    c.fillText(word, at, y);
    at += c.measureText(word).width + space;
  }
}

function fill(c: OffscreenCanvasRenderingContext2D, picture: ImageBitmap, x: number, y: number, width: number, height: number, across = 0.5): void {
  const scale = Math.max(width / picture.width, height / picture.height);
  const taken = [width / scale, height / scale] as const;
  c.drawImage(picture, (picture.width - taken[0]) * across, (picture.height - taken[1]) / 2, taken[0], taken[1], x, y, width, height);
}

function pictureOf(pictures: Pictures, name: Picture): ImageBitmap {
  const found = pictures.get(name);
  if (found === undefined) {
    throw new Error(`the picture ${name} was not loaded`);
  }
  return found;
}

function folio(c: OffscreenCanvasRenderingContext2D, number: number, color: string): void {
  c.fillStyle = color;
  c.font = `500 22px ${LABEL}`;
  const right = number % 2 === 1;
  c.textAlign = right ? "right" : "left";
  c.fillText(right ? `ZENITH    ${number}` : `${number}    ZENITH`, right ? PAGE[0] - MARGIN : MARGIN, PAGE[1] - 76);
  c.textAlign = "left";
}

function shadeFoot(c: OffscreenCanvasRenderingContext2D, height: number, strength: number): void {
  const shade = c.createLinearGradient(0, PAGE[1] - height, 0, PAGE[1]);
  shade.addColorStop(0, "rgb(8 9 11 / 0)");
  shade.addColorStop(1, `rgb(8 9 11 / ${strength})`);
  c.fillStyle = shade;
  c.fillRect(0, PAGE[1] - height, PAGE[0], height);
}

function blank(color: string): [OffscreenCanvas, OffscreenCanvasRenderingContext2D] {
  const [canvas, c] = surface(PAGE[0], PAGE[1]);
  c.fillStyle = color;
  c.fillRect(0, 0, PAGE[0], PAGE[1]);
  c.textBaseline = "alphabetic";
  return [canvas, c];
}

function opener(pictures: Pictures, article: Article, number: number): OffscreenCanvas {
  const [canvas, c] = blank(PAPER);
  fill(c, pictureOf(pictures, article.picture), 0, 0, PAGE[0], 1010);
  c.fillStyle = QUIET;
  c.font = `400 23px ${LABEL}`;
  c.fillText(article.caption, MARGIN, 1062);
  c.fillStyle = ACCENT;
  c.font = `600 27px ${LABEL}`;
  c.fillText(article.kicker, MARGIN, 1200);
  c.fillStyle = INK;
  c.font = `400 132px ${DISPLAY}`;
  const below = setLines(c, balanced(c, article.headline, PAGE[0] - 2 * MARGIN), MARGIN, 1340, 142);
  c.fillStyle = "#3d362e";
  c.font = `italic 46px ${TEXT}`;
  setLines(c, wrap(c, article.standfirst, PAGE[0] - 2 * MARGIN - 120), MARGIN, below + 10, 64);
  folio(c, number, QUIET);
  return canvas;
}

function story(article: Article, number: number): OffscreenCanvas {
  const [canvas, c] = blank(PAPER);
  c.fillStyle = ACCENT;
  c.font = `600 25px ${LABEL}`;
  c.fillText(article.kicker, MARGIN, 150);
  c.fillRect(MARGIN, 178, PAGE[0] - 2 * MARGIN, 2);
  c.fillStyle = INK;
  c.font = `46px ${TEXT}`;
  const width = (PAGE[0] - 2 * MARGIN - GAP) / 2;
  const lines = wrap(c, article.body, width);
  const half = Math.ceil(lines.length / 2);
  const leading = 71;
  lines.forEach((line, index) => {
    const second = index >= half;
    const x = MARGIN + (second ? width + GAP : 0);
    const y = 290 + (second ? index - half : index) * leading;
    if (index === lines.length - 1) {
      c.fillText(line, x, y);
    } else {
      justify(c, line, x, y, width);
    }
  });
  const foot = 290 + half * leading + 30;
  c.fillStyle = INK;
  c.fillRect(MARGIN, foot, PAGE[0] - 2 * MARGIN, 3);
  c.font = `italic 66px ${DISPLAY}`;
  setLines(c, wrap(c, article.standfirst, PAGE[0] - 2 * MARGIN), MARGIN, foot + 100, 82);
  folio(c, number, QUIET);
  return canvas;
}

function plate(pictures: Pictures, { picture, caption }: Plate, number: number): OffscreenCanvas {
  const [canvas, c] = blank("#0b0c0e");
  fill(c, pictureOf(pictures, picture), 0, 0, PAGE[0], PAGE[1]);
  shadeFoot(c, 420, 0.72);
  c.fillStyle = "#f3efe5";
  c.font = `italic 36px ${TEXT}`;
  setLines(c, wrap(c, caption, PAGE[0] - 2 * MARGIN), MARGIN, PAGE[1] - 170, 48);
  folio(c, number, "#d8d2c4");
  return canvas;
}

function numberOf(article: number): number {
  return 4 + article * 2 + (article > 1 ? 1 : 0);
}

export function pages(pictures: Pictures): OffscreenCanvas[] {
  const [first, second] = PLATES;
  const spreads = ARTICLES.flatMap((article, index) => {
    const number = numberOf(index);
    return [opener(pictures, article, number), story(article, number + 1)];
  });
  if (first === undefined || second === undefined) {
    throw new Error("the magazine needs two plates");
  }
  return [...spreads.slice(0, 4), plate(pictures, first, 8), ...spreads.slice(4), plate(pictures, second, 13)];
}

export function contents(): OffscreenCanvas {
  const [canvas, c] = blank(PAPER);
  c.fillStyle = INK;
  c.font = `400 112px ${DISPLAY}`;
  c.fillText("In this issue", MARGIN, 300);
  c.fillRect(MARGIN, 368, PAGE[0] - 2 * MARGIN, 3);
  ARTICLES.forEach((article, index) => {
    const y = 500 + index * 300;
    c.fillStyle = ACCENT;
    c.font = `600 25px ${LABEL}`;
    c.fillText(article.kicker, MARGIN, y);
    c.fillStyle = INK;
    c.font = `italic 62px ${DISPLAY}`;
    c.fillText(article.headline, MARGIN, y + 76);
    c.textAlign = "right";
    c.font = `62px ${DISPLAY}`;
    c.fillText(String(numberOf(index)), PAGE[0] - MARGIN, y + 76);
    c.textAlign = "left";
    c.fillStyle = "rgb(29 26 22 / 0.22)";
    c.fillRect(MARGIN, y + 150, PAGE[0] - 2 * MARGIN, 2);
  });
  c.fillStyle = QUIET;
  c.font = `italic 34px ${TEXT}`;
  setLines(c, wrap(c, "Every picture in these pages was drawn by the engine that is turning them.", PAGE[0] - 2 * MARGIN), MARGIN, 1790, 48);
  return canvas;
}

export function cover(pictures: Pictures): OffscreenCanvas {
  const [canvas, c] = blank("#000000");
  fill(c, pictureOf(pictures, "earth-dusk"), 0, 420, PAGE[0], PAGE[1] - 420, 0.44);
  shadeFoot(c, 900, 0.94);
  c.fillStyle = "#f6f1e6";
  c.textAlign = "center";
  c.font = `400 340px ${DISPLAY}`;
  const wide = c.measureText("Zenith").width;
  c.save();
  c.translate(PAGE[0] / 2, 372);
  c.scale((PAGE[0] - 2 * 96) / wide, 1);
  c.fillText("Zenith", 0, 0);
  c.restore();
  c.textAlign = "left";
  c.font = `500 25px ${LABEL}`;
  c.fillText("LIGHT, PAPER, WATER AND AIR", 100, 446);
  c.textAlign = "right";
  c.fillText("DRAWN AS YOU TURN IT", PAGE[0] - 100, 446);
  c.textAlign = "left";
  c.font = `400 118px ${DISPLAY}`;
  setLines(c, ["A planet in", "a single pass"], 100, PAGE[1] - 330, 124);
  c.font = `35px ${TEXT}`;
  c.fillText("Four million stars. How a page should bend. Sunlight in a pool.", 104, PAGE[1] - 116);
  return canvas;
}

export function back(pictures: Pictures): OffscreenCanvas {
  const [canvas, c] = blank("#0b0c0e");
  fill(c, pictureOf(pictures, "galaxy"), 0, 0, PAGE[0], PAGE[1]);
  return canvas;
}

export function spine(): OffscreenCanvas {
  const [canvas, c] = surface(SPINE_WIDTH, PAGE[1]);
  c.fillStyle = "#0b0c0e";
  c.fillRect(0, 0, SPINE_WIDTH, PAGE[1]);
  c.fillStyle = "#f6f1e6";
  c.translate(SPINE_WIDTH / 2, PAGE[1] / 2);
  c.rotate(Math.PI / 2);
  c.textAlign = "center";
  c.textBaseline = "middle";
  c.font = `66px ${DISPLAY}`;
  c.fillText("Zenith", 0, 0);
  return canvas;
}
