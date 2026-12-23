import type { Engine } from "zenith-web";

import { type Driver, calm, seeded, send, surface } from "../show";

const WIDTH = 1920;
const HEIGHT = 1080;
const SCALE = 1.25;
const OPEN = [-1.0e6, -1.0e6, 1.0e6, 1.0e6] as const;
const LOOK_YAW = 0.16;
const LOOK_PITCH = 0.09;
const RISE_SECONDS = 1.5;

type Draw = (c: OffscreenCanvasRenderingContext2D, random: () => number) => void;
type Sheet = {
  size: readonly [number, number];
  at: readonly [number, number];
  depth: number;
  lift: number;
  draw: Draw;
  drift?: (seconds: number) => readonly [number, number];
};

function fibre(c: OffscreenCanvasRenderingContext2D, random: () => number, width: number, height: number): void {
  c.save();
  c.globalCompositeOperation = "source-atop";
  for (let index = 0; index < (width * height) / 900; index += 1) {
    const x = random() * width;
    const y = random() * height;
    c.strokeStyle = random() > 0.5 ? "rgb(255 250 235 / 0.05)" : "rgb(40 25 10 / 0.045)";
    c.beginPath();
    c.moveTo(x, y);
    c.lineTo(x + (random() - 0.5) * 34, y + (random() - 0.5) * 16);
    c.stroke();
  }
  c.restore();
}

function outline(random: () => number, base: number, height: number, rough: number): number[] {
  const waves = Array.from({ length: 4 }, (_, octave) => ({
    length: (WIDTH * (0.62 + random() * 0.5)) / 2 ** octave,
    phase: random() * Math.PI * 2,
    tall: height * rough ** octave,
  }));
  return Array.from({ length: WIDTH / 8 + 1 }, (_, step) =>
    waves.reduce((y, wave) => y - (0.5 + 0.5 * Math.sin((step * 8 * Math.PI * 2) / wave.length + wave.phase)) * wave.tall, base),
  );
}

function hills(color: string, base: number, height: number, rough: number): Draw {
  return (c, random) => {
    const tops = outline(random, base, height, rough);
    c.fillStyle = color;
    c.beginPath();
    c.moveTo(0, HEIGHT);
    tops.forEach((y, step) => c.lineTo(step * 8, y));
    c.lineTo(WIDTH, HEIGHT);
    c.closePath();
    c.fill();
    fibre(c, random, WIDTH, HEIGHT);
  };
}

function pine(c: OffscreenCanvasRenderingContext2D, x: number, foot: number, tall: number): void {
  const wide = tall * 0.2;
  c.beginPath();
  c.moveTo(x, foot - tall);
  for (const [share, reach] of [
    [0.3, 0.42],
    [0.26, 0.2],
    [0.52, 0.68],
    [0.47, 0.36],
    [0.78, 0.92],
    [0.72, 0.5],
    [0.96, 1],
  ] as const) {
    c.lineTo(x + wide * reach, foot - tall * (1 - share));
  }
  for (const [share, reach] of [
    [0.96, 1],
    [0.72, 0.5],
    [0.78, 0.92],
    [0.47, 0.36],
    [0.52, 0.68],
    [0.26, 0.2],
    [0.3, 0.42],
  ] as const) {
    c.lineTo(x - wide * reach, foot - tall * (1 - share));
  }
  c.closePath();
  c.fill();
  c.fillRect(x - tall * 0.014, foot - tall * 0.06, tall * 0.028, tall * 0.1);
}

function forest(color: string, base: number, height: number, trees: number, tall: number): Draw {
  return (c, random) => {
    const tops = outline(random, base, height, 0.4);
    c.fillStyle = color;
    c.beginPath();
    c.moveTo(0, HEIGHT);
    tops.forEach((y, step) => c.lineTo(step * 8, y));
    c.lineTo(WIDTH, HEIGHT);
    c.closePath();
    c.fill();
    for (let tree = 0; tree < trees; tree += 1) {
      const x = ((tree + random() * 0.8) / trees) * WIDTH;
      const middle = Math.abs(x / WIDTH - 0.5) * 2;
      pine(c, x, (tops[Math.round(x / 8)] ?? base) + 10, tall * (0.35 + 0.65 * middle) * (0.7 + random() * 0.5));
    }
    fibre(c, random, WIDTH, HEIGHT);
  };
}

const cloud: Draw = (c, random) => {
  c.fillStyle = "#fbf4e4";
  for (const [x, y, rx, ry] of [
    [190, 92, 170, 34],
    [130, 74, 70, 40],
    [220, 58, 92, 50],
    [310, 80, 72, 34],
  ] as const) {
    c.beginPath();
    c.ellipse(x, y, rx, ry, 0, 0, Math.PI * 2);
    c.fill();
  }
  c.clearRect(0, 106, 420, 60);
  fibre(c, random, 420, 140);
};

const sun: Draw = (c, random) => {
  c.fillStyle = "#d9552f";
  c.beginPath();
  c.arc(170, 170, 160, 0, Math.PI * 2);
  c.fill();
  fibre(c, random, 340, 340);
};

const bird: Draw = (c) => {
  c.strokeStyle = "#27383b";
  c.lineWidth = 7;
  c.lineCap = "round";
  c.beginPath();
  c.moveTo(8, 22);
  c.quadraticCurveTo(28, 4, 44, 26);
  c.quadraticCurveTo(60, 4, 82, 18);
  c.stroke();
};

const heron: Draw = (c) => {
  c.fillStyle = "#1a2a2d";
  c.beginPath();
  c.moveTo(66, 214);
  c.quadraticCurveTo(40, 150, 96, 128);
  c.quadraticCurveTo(122, 112, 104, 78);
  c.quadraticCurveTo(92, 48, 112, 34);
  c.lineTo(176, 46);
  c.lineTo(126, 52);
  c.quadraticCurveTo(116, 60, 126, 82);
  c.quadraticCurveTo(142, 126, 118, 158);
  c.quadraticCurveTo(100, 190, 66, 214);
  c.fill();
  c.fillRect(88, 170, 4, 170);
  c.fillRect(106, 160, 4, 180);
};

const reeds: Draw = (c, random) => {
  c.strokeStyle = "#142225";
  c.fillStyle = "#142225";
  c.lineCap = "round";
  for (let index = 0; index < 90; index += 1) {
    const side = index % 2 === 0 ? random() ** 2 * 0.34 : 1 - random() ** 2 * 0.3;
    const x = side * WIDTH;
    const tall = 120 + random() * 250;
    const lean = (random() - 0.5) * 90;
    c.lineWidth = 3 + random() * 3;
    c.beginPath();
    c.moveTo(x, HEIGHT);
    c.quadraticCurveTo(x, HEIGHT - tall * 0.6, x + lean, HEIGHT - tall);
    c.stroke();
    if (random() > 0.62) {
      c.save();
      c.translate(x + lean, HEIGHT - tall);
      c.rotate(lean / 260);
      c.beginPath();
      c.ellipse(0, 0, 7, 32, 0, 0, Math.PI * 2);
      c.fill();
      c.restore();
    }
  }
};

const FULL = [WIDTH, HEIGHT] as const;
const ORIGIN = [0, 0] as const;

const SHEETS: readonly Sheet[] = [
  { size: [340, 340], at: [1080, 210], depth: -0.55, lift: 10, draw: sun },
  { size: [420, 140], at: [330, 210], depth: -0.45, lift: 14, draw: cloud, drift: (t) => [Math.sin(t / 23) * 90, 0] },
  { size: [420, 140], at: [1330, 330], depth: -0.35, lift: 14, draw: cloud, drift: (t) => [Math.sin(t / 31 + 2) * 70, 0] },
  { size: FULL, at: ORIGIN, depth: -0.3, lift: 12, draw: hills("#d8b48a", 690, 230, 0.42) },
  { size: FULL, at: ORIGIN, depth: -0.12, lift: 14, draw: hills("#b98d6d", 770, 190, 0.46) },
  { size: [90, 40], at: [760, 330], depth: 0, lift: 12, draw: bird, drift: (t) => [((t * 26) % 1500) - 500, Math.sin(t * 1.3) * 12] },
  { size: [90, 40], at: [690, 372], depth: 0.02, lift: 12, draw: bird, drift: (t) => [((t * 26) % 1500) - 500, Math.sin(t * 1.3 + 1) * 12] },
  { size: FULL, at: ORIGIN, depth: 0.08, lift: 16, draw: forest("#7d7a68", 830, 130, 34, 130) },
  { size: FULL, at: ORIGIN, depth: 0.3, lift: 18, draw: forest("#4d6260", 910, 110, 24, 230) },
  { size: FULL, at: ORIGIN, depth: 0.55, lift: 22, draw: forest("#2c4447", 1000, 70, 15, 400) },
  { size: [200, 350], at: [1180, 756], depth: 0.62, lift: 14, draw: heron },
  { size: FULL, at: ORIGIN, depth: 0.95, lift: 30, draw: reeds },
];

function printSheets(engine: Engine): void {
  SHEETS.forEach(({ size: [width, height], draw }, slot) => {
    const [canvas, c] = surface(Math.round(width * SCALE), Math.round(height * SCALE));
    c.scale(SCALE, SCALE);
    draw(c, seeded(slot * 977 + 41));
    engine.print(slot, canvas);
  });
}

function crop(aspect: number): [number, number, number, number] {
  const wide = Math.min(WIDTH, HEIGHT * aspect);
  const tall = wide / aspect;
  return [Math.max(0, Math.min(WIDTH - wide, 1130 - wide / 2)), HEIGHT - tall, wide, tall];
}

class Diorama implements Driver {
  private readonly listening = new AbortController();
  private readonly wanted: [number, number] = [0, 0];
  private readonly look: [number, number] = [0, 0];
  private began = 0;
  private last = 0;
  private touched = false;

  constructor(
    private readonly engine: Engine,
    private readonly canvas: HTMLCanvasElement,
    private readonly still: boolean,
  ) {
    canvas.addEventListener("pointermove", (event) => this.lean(event), { signal: this.listening.signal });
  }

  close(): void {
    this.listening.abort();
  }

  tick(now: number): void {
    if (this.began === 0 || !this.engine.ready) {
      this.began = now;
      this.last = now;
    }
    const seconds = this.still ? 0 : (now - this.began) / 1000;
    const step = Math.min(1, ((now - this.last) / 1000) * 5);
    this.last = now;
    if (!this.touched && !this.still) {
      this.wanted[0] = Math.sin(seconds * 0.35) * LOOK_YAW * 0.6;
      this.wanted[1] = Math.sin(seconds * 0.23) * LOOK_PITCH * 0.4;
    }
    this.look[0] += (this.wanted[0] - this.look[0]) * step;
    this.look[1] += (this.wanted[1] - this.look[1]) * step;
    const aspect = this.canvas.clientWidth / Math.max(1, this.canvas.clientHeight);
    send(this.engine, ["stage", ...crop(aspect), 0.949, 0.875, 0.73, 0.99, 0.95, 0.85, 1, 0.98, 0.92, 1240, 380, 900]);
    send(this.engine, ["look", this.look[0], this.look[1], 0, 1.6, seconds]);
    this.engine.command("sheets", Float32Array.from(SHEETS.flatMap((sheet, slot) => this.row(sheet, slot, seconds))));
  }

  private row({ size: [width, height], at, depth, lift, drift }: Sheet, slot: number, seconds: number): number[] {
    const [dx, dy] = drift?.(seconds) ?? [0, 0];
    const share = this.still ? 1 : Math.max(0, Math.min(1, (seconds - 0.1 * slot) / RISE_SECONDS));
    const risen = 1 - (1 - share) ** 3;
    const full = width === WIDTH;
    return [
      ...[1, 0, 0, 1],
      ...[0, 0, 1, 1],
      ...[at[0] + dx, at[1] + dy + (1 - risen) * (full ? 420 : 90), depth, full ? 1 : risen],
      ...[0, 0, width, height],
      ...OPEN,
      ...[0, 0, 0, 0],
      ...(full ? [220, 0, 220, 160] : [0, 0, 0, 0]),
      ...[lift, 0.34, 0.3, 0],
      ...[slot, 0, 0, 0],
    ];
  }

  private lean(event: PointerEvent): void {
    const rect = this.canvas.getBoundingClientRect();
    this.touched = true;
    this.wanted[0] = ((event.clientX - rect.left) / rect.width - 0.5) * -2 * LOOK_YAW;
    this.wanted[1] = ((event.clientY - rect.top) / rect.height - 0.5) * 2 * LOOK_PITCH;
  }
}

export function driveDiorama(engine: Engine, canvas: HTMLCanvasElement): Promise<Driver> {
  printSheets(engine);
  return Promise.resolve(new Diorama(engine, canvas, calm()));
}
