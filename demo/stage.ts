import init, { Engine, type EnginePower } from "zenith-web";

import { DEMO_MOUNTS, type StatsReport, message, parseCommands, post, readStats, requireElement } from "./shared";

const STEP_MS = 1000 / 60;
const SETTLE_LIMIT_FRAMES = 1800;
const QUIET_FRAMES = 30;
const TIMED_FRAMES = 180;
const TURN_FRAMES = 240;
const TURN_RATE = 0.1;
const ZOOM_FRAMES = 180;
const START = { turn: -1.833, tilt: 0.35 };
const PAPERS: Record<string, { color: string; halo: [number, number, number] }> = {
  night: { color: "#100E0B", halo: [1.3, 0, 0.5] },
  day: { color: "#F4F0E6", halo: [0.7, 1.2, 1] },
};

type Phase = { name: string; frames: number; stats: StatsReport };

type Report = {
  name: string;
  userAgent: string;
  paper: string;
  power: EnginePower;
  createMs: number | null;
  cssSize: number;
  pixels: [number, number];
  phases: Phase[];
  shots: string[];
  wheelPrevented: boolean | null;
  alpha: Record<string, { corner: number; centre: number }>;
  errors: string[];
  error: string | null;
};

const canvas = requireElement("zenith", HTMLCanvasElement);
const status = requireElement("status", HTMLPreElement);
const params = new URLSearchParams(location.search);
const name = params.get("name") ?? "stage";
const paperName = params.get("paper") ?? "night";
const paper = PAPERS[paperName];
const css = Number(params.get("css") ?? "700");
const zoomTo = Number(params.get("zoom") ?? "4");
const dpr = 2;
const power: EnginePower = params.get("power") === "low-power" ? "low-power" : "high-performance";
const pose = new Float32Array(8);
let now = 0;

function nextFrame(): Promise<void> {
  return new Promise((done) => requestAnimationFrame(() => done()));
}

function stage(engine: Engine, turn: number, tilt: number, zoom: number): void {
  pose.set([turn, tilt, 4.7, css / 2, css / 2, css * zoom, css, css]);
  engine.command("stage", pose);
}

async function step(engine: Engine): Promise<void> {
  await nextFrame();
  now += STEP_MS;
  engine.frame(now);
}

async function settle(engine: Engine): Promise<number> {
  let quiet = 0;
  for (let frame = 1; frame <= SETTLE_LIMIT_FRAMES; frame += 1) {
    await step(engine);
    quiet = engine.ready ? quiet + 1 : 0;
    if (quiet >= QUIET_FRAMES) {
      return frame;
    }
  }
  throw new Error(`the stage was not ready within ${SETTLE_LIMIT_FRAMES} frames`);
}

function composite(color: string): Promise<Blob> {
  const surface = document.createElement("canvas");
  surface.width = canvas.width;
  surface.height = canvas.height;
  const context = surface.getContext("2d");
  if (context === null) {
    throw new Error("no 2d context for the paper composite");
  }
  context.fillStyle = color;
  context.fillRect(0, 0, surface.width, surface.height);
  context.drawImage(canvas, 0, 0);
  return new Promise((resolve, reject) => {
    surface.toBlob((blob) => (blob === null ? reject(new Error("toBlob produced no image")) : resolve(blob)), "image/png");
  });
}

function alphaAt(x: number, y: number): number {
  const surface = document.createElement("canvas");
  surface.width = 1;
  surface.height = 1;
  const context = surface.getContext("2d", { willReadFrequently: true });
  if (context === null) {
    throw new Error("no 2d context for the alpha probe");
  }
  context.drawImage(canvas, x, y, 1, 1, 0, 0, 1, 1);
  return context.getImageData(0, 0, 1, 1).data[3] ?? Number.NaN;
}

async function shoot(engine: Engine, report: Report, label: string): Promise<void> {
  if (paper === undefined) {
    return;
  }
  await nextFrame();
  now += STEP_MS;
  engine.frame(now);
  const shot = composite(paper.color);
  report.alpha[label] = { corner: alphaAt(2, 2), centre: alphaAt(canvas.width / 2, canvas.height / 2) };
  const shotName = `${name}-${label}`;
  await post(`/shot?name=${encodeURIComponent(shotName)}`, await shot, "image/png");
  report.shots.push(shotName);
}

async function timed(engine: Engine, report: Report, label: string, frames: number, move: (frame: number) => void): Promise<void> {
  engine.reset_stats();
  for (let frame = 0; frame < frames; frame += 1) {
    move(frame);
    await step(engine);
  }
  report.phases.push({ name: label, frames, stats: readStats(engine) });
}

async function run(): Promise<void> {
  const report: Report = {
    name,
    userAgent: navigator.userAgent,
    paper: paperName,
    power,
    createMs: null,
    cssSize: css,
    pixels: [css * dpr, css * dpr],
    phases: [],
    shots: [],
    wheelPrevented: null,
    alpha: {},
    errors: [],
    error: null,
  };
  try {
    if (paper === undefined) {
      throw new Error(`paper must be ${Object.keys(PAPERS).join(" or ")}, got ${paperName}`);
    }
    document.body.style.background = paper.color;
    canvas.style.width = `${css}px`;
    canvas.style.height = `${css}px`;
    await init();
    const creating = performance.now();
    const engine = await Engine.create(canvas, {
      scene: "planet",
      transparent: true,
      input: false,
      power,
      size: [css * dpr, css * dpr],
      mounts: DEMO_MOUNTS,
    });
    report.createMs = performance.now() - creating;
    engine.set_error_callback((text: string) => {
      report.errors.push(text);
    });
    engine.set_fixed_size(css * dpr, css * dpr);
    engine.set_quality("full");
    engine.command("sky", Float32Array.of(0));
    engine.command("halo", Float32Array.from(paper.halo));
    engine.command("detail", Float32Array.of(0));
    engine.command("budget", Float32Array.of(96));
    for (const [command, values] of parseCommands(params.get("cmd") ?? "")) {
      engine.command(command, values);
    }
    stage(engine, START.turn, START.tilt, 1);
    status.textContent = "settling";
    await settle(engine);
    const wheel = new WheelEvent("wheel", { deltaY: 120, bubbles: true, cancelable: true });
    canvas.dispatchEvent(wheel);
    report.wheelPrevented = wheel.defaultPrevented;
    await timed(engine, report, "rest", TIMED_FRAMES, () => {});
    await shoot(engine, report, "rest");
    status.textContent = "turning";
    await timed(engine, report, "turn", TURN_FRAMES, (frame) => {
      stage(engine, START.turn + (frame * TURN_RATE) / 60, START.tilt, 1);
    });
    await shoot(engine, report, "turn");
    const turned = START.turn + (TURN_FRAMES * TURN_RATE) / 60;
    status.textContent = "zooming";
    await timed(engine, report, "zoom", ZOOM_FRAMES, (frame) => {
      const t = (frame + 1) / ZOOM_FRAMES;
      const eased = t * t * (3 - 2 * t);
      stage(engine, turned, START.tilt, 1 + (zoomTo - 1) * eased);
    });
    await settle(engine);
    await timed(engine, report, "zoomed", TIMED_FRAMES, () => {});
    await shoot(engine, report, "zoomed");
    engine.free();
    status.textContent = "done";
  } catch (error) {
    report.error = message(error);
    status.textContent = report.error;
  }
  await post(`/report?name=${encodeURIComponent(name)}`, JSON.stringify(report, null, 2), "application/json");
}

await run();
