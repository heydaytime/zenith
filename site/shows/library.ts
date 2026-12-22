import type { Engine } from "zenith-web";

import { type Driver, calm, send, surface } from "../show";

const BOARD = [768, 960] as const;
const SPINE = [192, 960] as const;
const PRINTS_PER_CASE = 6;
const BOARD_WIDTH = 0.8;
const GAP = 0.016;
const TURNED_GAP = 0.13;
const FORWARD = 0.57;
const COVER_YAW = -Math.PI / 2;
const STIFFNESS = 9;
const DISPLAY = "'Didot', 'Bodoni 72', 'Playfair Display', Georgia, serif";
const FLAT = "rgb(0 128 40)";

type Rgb = readonly [number, number, number];
type Emblem = (c: OffscreenCanvasRenderingContext2D) => void;
type Volume = {
  title: string;
  cloth: Rgb;
  foil: string;
  thickness: number;
  round: boolean;
  material: number;
  gilt: boolean;
  emblem: Emblem;
};

const LINEN = 0;
const BUCKRAM = 1;
const CANVAS = 2;
const LEATHER = 3;
const PAPER = 4;
const MATTE = 5;
const GOLD = "#d6a453";
const SILVER = "#c9ccd0";
const CREAM = "#efe6d2";

function circle(c: OffscreenCanvasRenderingContext2D, x: number, y: number, radius: number): void {
  c.beginPath();
  c.arc(x, y, radius, 0, Math.PI * 2);
}

const sun: Emblem = (c) => {
  circle(c, 0, 0, 92);
  c.fill();
  for (let ray = 0; ray < 24; ray += 1) {
    c.save();
    c.rotate((ray * Math.PI) / 12);
    c.fillRect(-3, -(ray % 2 === 0 ? 210 : 176), 6, ray % 2 === 0 ? 90 : 56);
    c.restore();
  }
};

const waves: Emblem = (c) => {
  for (let row = -3; row <= 3; row += 1) {
    c.beginPath();
    for (let x = -210; x <= 210; x += 6) {
      c.lineTo(x, row * 46 + Math.sin(x / 34 + row) * 14);
    }
    c.stroke();
  }
};

const globe: Emblem = (c) => {
  circle(c, 0, 0, 200);
  c.stroke();
  for (const width of [0.35, 0.75]) {
    c.beginPath();
    c.ellipse(0, 0, 200 * width, 200, 0, 0, Math.PI * 2);
    c.stroke();
  }
  for (const y of [-110, 0, 110]) {
    const half = Math.sqrt(200 * 200 - y * y);
    c.beginPath();
    c.moveTo(-half, y);
    c.lineTo(half, y);
    c.stroke();
  }
};

const rings: Emblem = (c) => {
  for (const radius of [40, 80, 120, 160, 200]) {
    circle(c, 0, 0, radius);
    c.stroke();
  }
};

const spiral: Emblem = (c) => {
  for (const arm of [0, Math.PI]) {
    c.beginPath();
    for (let turn = 0; turn < 9; turn += 0.1) {
      const radius = 12 * Math.exp(turn * 0.32);
      c.lineTo(Math.cos(turn + arm) * radius, Math.sin(turn + arm) * radius);
    }
    c.stroke();
  }
};

const grid: Emblem = (c) => {
  for (let row = 0; row < 5; row += 1) {
    for (let column = 0; column < 5; column += 1) {
      const size = 62 - Math.abs(row - 2) * 10 - Math.abs(column - 2) * 10;
      c.fillRect((column - 2) * 84 - size / 2, (row - 2) * 84 - size / 2, size, size);
    }
  }
};

const sheets: Emblem = (c) => {
  for (let sheet = 0; sheet < 6; sheet += 1) {
    c.beginPath();
    c.moveTo(-190, 120 - sheet * 50);
    c.quadraticCurveTo(0, 30 - sheet * 50 - sheet * 16, 190, 120 - sheet * 50);
    c.stroke();
  }
};

const moon: Emblem = (c) => {
  c.beginPath();
  c.arc(0, 0, 180, Math.PI * 0.5, Math.PI * 1.5);
  c.ellipse(0, 0, 90, 180, 0, Math.PI * 1.5, Math.PI * 0.5, true);
  c.fill();
};

const VOLUMES: readonly Volume[] = [
  { title: "Night", cloth: [24, 33, 52], foil: SILVER, thickness: 0.13, round: true, material: BUCKRAM, gilt: false, emblem: moon },
  { title: "Oceans", cloth: [33, 84, 98], foil: GOLD, thickness: 0.17, round: true, material: LINEN, gilt: true, emblem: waves },
  { title: "Paper", cloth: [222, 211, 186], foil: "#8a4a2f", thickness: 0.09, round: false, material: PAPER, gilt: false, emblem: sheets },
  { title: "Light", cloth: [198, 142, 58], foil: CREAM, thickness: 0.15, round: true, material: LINEN, gilt: false, emblem: sun },
  { title: "Tiles", cloth: [74, 92, 80], foil: CREAM, thickness: 0.11, round: false, material: CANVAS, gilt: false, emblem: grid },
  { title: "Worlds", cloth: [104, 34, 32], foil: GOLD, thickness: 0.2, round: true, material: LEATHER, gilt: true, emblem: globe },
  { title: "Echoes", cloth: [196, 187, 170], foil: "#2f4a5a", thickness: 0.1, round: false, material: MATTE, gilt: false, emblem: rings },
  { title: "Stars", cloth: [38, 40, 48], foil: GOLD, thickness: 0.18, round: true, material: LEATHER, gilt: true, emblem: spiral },
  { title: "Rain", cloth: [118, 139, 148], foil: CREAM, thickness: 0.12, round: true, material: LINEN, gilt: false, emblem: waves },
];
const SHELF = [...VOLUMES.keys(), ...VOLUMES.keys()];
const FIRST_OPEN = 5;

function css([red, green, blue]: Rgb): string {
  return `rgb(${red} ${green} ${blue})`;
}

function linear(channel: number): number {
  const unit = channel / 255;
  return unit <= 0.04045 ? unit / 12.92 : ((unit + 0.055) / 1.055) ** 2.4;
}

function drawBoard(c: OffscreenCanvasRenderingContext2D, volume: Volume, ink: string): void {
  c.fillStyle = ink;
  c.strokeStyle = ink;
  c.lineWidth = 5;
  c.strokeRect(62, 62, BOARD[0] - 124, BOARD[1] - 124);
  c.lineWidth = 2;
  c.strokeRect(76, 76, BOARD[0] - 152, BOARD[1] - 152);
  c.save();
  c.translate(BOARD[0] / 2, 400);
  c.lineWidth = 7;
  volume.emblem(c);
  c.restore();
  c.textAlign = "center";
  c.font = `92px ${DISPLAY}`;
  c.fillText(volume.title, BOARD[0] / 2, 790);
}

function drawSpine(c: OffscreenCanvasRenderingContext2D, volume: Volume, ink: string): void {
  c.fillStyle = ink;
  for (const y of [70, 84, SPINE[1] - 90, SPINE[1] - 76]) {
    c.fillRect(0, y, SPINE[0], y === 70 || y === SPINE[1] - 76 ? 6 : 2);
  }
  c.save();
  c.translate(SPINE[0] / 2, SPINE[1] / 2);
  c.rotate(Math.PI / 2);
  c.scale(1, 0.14 / volume.thickness);
  c.textAlign = "center";
  c.textBaseline = "middle";
  c.font = `96px ${DISPLAY}`;
  c.fillText(volume.title, 0, 0);
  c.restore();
}

type Draw = (c: OffscreenCanvasRenderingContext2D, volume: Volume, ink: string) => void;

function face([width, height]: readonly [number, number], volume: Volume, draw: Draw): [OffscreenCanvas, OffscreenCanvas] {
  const [colors, c] = surface(width, height);
  c.fillStyle = css(volume.cloth);
  c.fillRect(0, 0, width, height);
  draw(c, volume, volume.foil);
  const [relief, r] = surface(width, height);
  r.fillStyle = FLAT;
  r.fillRect(0, 0, width, height);
  draw(r, volume, "rgb(255 70 255)");
  return [colors, relief];
}

function bind(engine: Engine): void {
  VOLUMES.forEach((volume, index) => {
    const board = face(BOARD, volume, drawBoard);
    const spine = face(SPINE, volume, drawSpine);
    [...board, ...spine, ...board].forEach((print, slot) => engine.print(index * PRINTS_PER_CASE + slot, print));
  });
}

type Book = { volume: Volume; caseIndex: number; turn: number; speed: number; lift: number };

class Library implements Driver {
  private readonly books: Book[];
  private readonly listening = new AbortController();
  private open: number;
  private center = 0;
  private started = false;
  private last = 0;
  private hovered = -1;
  private places: { x: number; half: number }[] = [];

  constructor(
    private readonly engine: Engine,
    private readonly canvas: HTMLCanvasElement,
    private readonly still: boolean,
  ) {
    this.books = SHELF.flatMap((caseIndex) => {
      const volume = VOLUMES[caseIndex];
      return volume === undefined ? [] : [{ volume, caseIndex, turn: 0, speed: 0, lift: 0 }];
    });
    this.open = FIRST_OPEN;
    const { signal } = this.listening;
    canvas.addEventListener("pointermove", (event) => this.hover(event), { signal });
    canvas.addEventListener("pointerleave", () => this.rest(), { signal });
    canvas.addEventListener("click", (event) => this.choose(event), { signal });
    window.addEventListener("keydown", (event) => this.key(event), { signal });
  }

  close(): void {
    this.canvas.style.cursor = "";
    this.listening.abort();
  }

  tick(now: number): void {
    const seconds = this.last === 0 ? 0 : Math.min(1 / 20, (now - this.last) / 1000);
    this.last = now;
    this.books.forEach((book, index) => {
      const target = index === this.open ? 1 : 0;
      if (this.still) {
        book.turn = target;
      } else {
        const pull = STIFFNESS * STIFFNESS * (target - book.turn) - 2 * STIFFNESS * book.speed;
        book.speed += pull * seconds;
        book.turn += book.speed * seconds;
      }
      const lifted = index === this.hovered && index !== this.open ? 0.045 : 0;
      book.lift += (lifted - book.lift) * Math.min(1, seconds * 12);
    });
    this.arrange(seconds);
    this.stage();
  }

  private arrange(seconds: number): void {
    let edge = 0;
    this.places = this.books.map(({ volume, turn }) => {
      const width = volume.thickness + (BOARD_WIDTH - volume.thickness) * turn;
      const gap = GAP + TURNED_GAP * turn;
      const place = { x: edge + gap + width / 2, half: width / 2 };
      edge += width + 2 * gap;
      return place;
    });
    const wanted = this.places[this.open]?.x ?? 0;
    const step = this.started && !this.still ? Math.min(1, seconds * 7) : 1;
    this.center += (wanted - this.center) * step;
    this.started = true;
  }

  private bookPixels(): number {
    return Math.min(this.canvas.clientHeight * 0.56, this.canvas.clientWidth * 0.62);
  }

  private stage(): void {
    const { clientWidth: width, clientHeight: height } = this.canvas;
    const tall = this.bookPixels();
    send(this.engine, ["stage", width, height, tall, tall * 3.5, width / 2, height * 0.47, 1, 0.62]);
    this.engine.command("volumes", Float32Array.from(this.books.flatMap((book, index) => this.row(book, this.places[index]?.x ?? 0))));
  }

  private row({ volume, caseIndex, turn, lift }: Book, x: number): number[] {
    const cloth = volume.cloth.map(linear);
    const edges = volume.gilt ? [0.86, 0.6, 0.24] : [0.78, 0.71, 0.57];
    return [
      ...[caseIndex, x - this.center, lift, FORWARD * turn, COVER_YAW * turn, 0, 0],
      ...[1, 1, volume.thickness, volume.round ? 1 : 0, volume.material, volume.gilt ? 1 : 0, 1, 1, 1],
      ...cloth,
      ...[0.72, 0.66, 0.54],
      ...[0.6, 0.08, 0.05],
      ...[0.8, 0.74, 0.6],
      ...edges,
    ];
  }

  private at(event: MouseEvent): number {
    const rect = this.canvas.getBoundingClientRect();
    const x = (event.clientX - rect.left - rect.width / 2) / this.bookPixels() + this.center;
    const y = (event.clientY - rect.top - rect.height * 0.47) / this.bookPixels();
    return Math.abs(y) > 0.6 ? -1 : this.places.findIndex((place) => Math.abs(place.x - x) <= place.half + GAP);
  }

  private hover(event: PointerEvent): void {
    this.hovered = event.pointerType === "mouse" ? this.at(event) : -1;
    this.canvas.style.cursor = this.hovered >= 0 && this.hovered !== this.open ? "pointer" : "";
  }

  private rest(): void {
    this.hovered = -1;
  }

  private choose(event: MouseEvent): void {
    const index = this.at(event);
    if (index >= 0) {
      this.open = index;
    }
  }

  private key(event: KeyboardEvent): void {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (step !== 0) {
      this.open = Math.max(0, Math.min(this.books.length - 1, this.open + step));
      event.preventDefault();
    }
  }
}

export function driveLibrary(engine: Engine, canvas: HTMLCanvasElement): Promise<Driver> {
  bind(engine);
  return Promise.resolve(new Library(engine, canvas, calm()));
}
