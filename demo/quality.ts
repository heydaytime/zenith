import init, { Engine } from "zenith-web";

import { type Pictures, cover, loadPictures, pages, spine } from "../site/shows/magazine-prints";
import { DEMO_MOUNTS, type StatsReport, message, nextFrame, post, readStats, requireElement } from "./shared";

const QUIET_FRAMES = 30;
const SETTLE_LIMIT_FRAMES = 1800;
const MEASURE_FRAMES = 360;
const LEAVES = 12;
const OPEN_LEAVES = 6;
const TURN_PER_SECOND = 0.02;
const LEVELS = ["full", "high", "medium", "low", "minimum"];
const SETTLED_LIMIT_FRAMES = 600;
const PAGE_SLOTS = 2 * LEAVES;
const DISPLAY_HZ = 60;

type Pose = "held" | "open" | "planet";
type Mode = "levels" | "governor" | "settled" | "unbind";
type Phase = { name: string; frames: number; stats: StatsReport };
type Change = { atMs: number; quality: string; scale: number };
type Segment = {
  load: number;
  seconds: number;
  first: string;
  last: string;
  changes: Change[];
  settledAfterMs: number;
  quietMs: number;
  missed: number;
  frames: number;
  refreshHz: number;
  budgetMs: number;
  gpuP50: number;
};
type Report = {
  name: string;
  userAgent: string;
  pose: Pose;
  mode: Mode;
  pixels: [number, number];
  phases: Phase[];
  segments: Segment[];
  checks: Record<string, number | boolean | string>;
  shots: string[];
  errors: string[];
  error: string | null;
};

const canvas = requireElement("zenith", HTMLCanvasElement);
const status = requireElement("status", HTMLPreElement);
const params = new URLSearchParams(location.search);
const name = params.get("name") ?? "quality";
const poseName = params.get("pose") ?? "held";
const shots = params.get("shots") === "1";
const load = Number(params.get("load") ?? "1");
const modeName = params.get("mode") ?? "levels";
const levels = (params.get("levels") ?? LEVELS.join(",")).split(",");
const loads = (params.get("loads") ?? "1,2,3,4,1").split(",").map(Number);
const segmentSeconds = Number(params.get("seconds") ?? "25");
const forcedHz = params.get("hz") === null ? null : Number(params.get("hz"));

function isPose(value: string): value is Pose {
  return value === "held" || value === "open" || value === "planet";
}

function isMode(value: string): value is Mode {
  return value === "levels" || value === "governor" || value === "settled" || value === "unbind";
}

class Stage {
  private turn = -1.833;
  private readonly pose = new Float32Array(8);
  private synthetic: number | null = null;

  constructor(
    readonly engine: Engine,
    readonly kind: Pose,
  ) {}

  async frame(): Promise<number> {
    const real = await nextFrame();
    if (this.kind === "planet") {
      this.turn += TURN_PER_SECOND / 60;
      this.pose.set([this.turn, 0.35, 4.7, 325, 325, 650, 650, 650]);
      this.engine.command("stage", this.pose);
    }
    if (forcedHz === null) {
      this.engine.frame(real);
      return real;
    }
    for (let step = 0; step < Math.max(1, Math.round(forcedHz / DISPLAY_HZ)); step += 1) {
      this.synthetic = (this.synthetic ?? real) + 1000 / forcedHz;
      this.engine.frame(this.synthetic);
    }
    return real;
  }
}

function send(engine: Engine, command: string, ...values: number[]): void {
  engine.command(command, Float32Array.from(values));
}

function dressMagazine(engine: Engine, kind: Pose, pictures: Pictures): void {
  send(engine, "key", 1.25, 0.9);
  send(engine, "fill", 4);
  send(engine, "kicker", 0.8);
  send(engine, "env", 1.6, -90);
  send(engine, "focus", 8);
  const front = cover(pictures);
  engine.print(0, front);
  engine.print(2, spine());
  engine.print(3, front);
  if (kind === "held") {
    send(engine, "camera", 0, 4.84, 0, 0, 0, 0, 0, 0, -1, 24);
    send(engine, "book", 0, 1.05, 0, -0.7, 0.1, 0.1, 0.7, 1);
    return;
  }
  send(engine, "leaves", LEAVES);
  send(engine, "camera", 0, 2.7, 0, 0, 0, 0, 0, 0, -1, 24);
  send(engine, "book", 0.375, 0.04125, 0, -Math.SQRT1_2, 0, 0, Math.SQRT1_2, 1);
  send(engine, "cover", Math.PI);
  for (let leaf = 0; leaf < OPEN_LEAVES; leaf += 1) {
    send(engine, "leaf", leaf, Math.PI);
  }
  const printed = pages(pictures);
  for (let face = 0; face < 2 * LEAVES; face += 1) {
    const print = printed[face % printed.length];
    if (print !== undefined) {
      engine.print(16 + face, print);
    }
  }
}

function dressPlanet(engine: Engine): void {
  send(engine, "sky", 0);
  send(engine, "detail", 0);
  send(engine, "budget", 96);
  send(engine, "cities", 0.12);
  send(engine, "sun_view", -0.62, 0.38, 0.69);
  send(engine, "halo", 1.3, 0, 0.5);
}

async function settle(stage: Stage): Promise<void> {
  let quiet = 0;
  for (let frame = 0; frame < SETTLE_LIMIT_FRAMES; frame += 1) {
    await stage.frame();
    quiet = stage.engine.ready ? quiet + 1 : 0;
    if (quiet >= QUIET_FRAMES) {
      return;
    }
  }
  throw new Error(`the ${stage.kind} pose was not ready within ${SETTLE_LIMIT_FRAMES} frames`);
}

function capture(): Promise<Blob> {
  const copy = document.createElement("canvas");
  copy.width = canvas.width;
  copy.height = canvas.height;
  const context = copy.getContext("2d");
  if (context === null) {
    throw new Error("no 2d context for a capture");
  }
  context.fillStyle = "#100e0b";
  context.fillRect(0, 0, copy.width, copy.height);
  context.drawImage(canvas, 0, 0);
  return new Promise((resolve, reject) => {
    copy.toBlob((blob) => (blob === null ? reject(new Error("toBlob produced no image")) : resolve(blob)), "image/png");
  });
}

async function shoot(stage: Stage, report: Report, label: string): Promise<void> {
  await stage.frame();
  const shot = `${name}-${label}`;
  await post(`/shot?name=${encodeURIComponent(shot)}`, await capture(), "image/png");
  report.shots.push(shot);
}

async function measure(stage: Stage, report: Report, label: string): Promise<void> {
  status.textContent = `measuring ${label}`;
  await settle(stage);
  stage.engine.reset_stats();
  for (let frame = 0; frame < MEASURE_FRAMES; frame += 1) {
    await stage.frame();
  }
  report.phases.push({ name: label, frames: MEASURE_FRAMES, stats: readStats(stage.engine) });
  if (shots) {
    await shoot(stage, report, label);
  }
}

function governorState(engine: Engine): { quality: string; scale: number; refreshHz: number; budgetMs: number; gpuP50: number } {
  const stats = engine.stats();
  try {
    return { quality: stats.quality, scale: stats.render_scale, refreshHz: stats.refresh_hz, budgetMs: stats.budget_ms, gpuP50: stats.gpu_p50 };
  } finally {
    stats.free();
  }
}

async function segment(stage: Stage): Promise<Segment> {
  const engine = stage.engine;
  const first = governorState(engine);
  const segmentLoad = engine.load;
  const changes: Change[] = [];
  let last = first;
  let previous: number | null = null;
  let missed = 0;
  let count = 0;
  const started = performance.now();
  const end = started + segmentSeconds * 1000;
  engine.reset_stats();
  while (performance.now() < end) {
    const now = await stage.frame();
    count += 1;
    const displayHz = forcedHz === null ? last.refreshHz : DISPLAY_HZ;
    if (previous !== null && now - previous > 1.5 * (1000 / displayHz)) {
      missed += 1;
    }
    previous = now;
    const state = governorState(engine);
    if (state.quality !== last.quality || state.scale !== last.scale) {
      changes.push({ atMs: Math.round(now - started), quality: state.quality, scale: state.scale });
    }
    last = state;
  }
  const settledAfterMs = changes.at(-1)?.atMs ?? 0;
  return {
    load: segmentLoad,
    seconds: segmentSeconds,
    first: first.quality,
    last: last.quality,
    changes,
    settledAfterMs,
    quietMs: Math.round(performance.now() - started) - settledAfterMs,
    missed,
    frames: count,
    refreshHz: last.refreshHz,
    budgetMs: last.budgetMs,
    gpuP50: last.gpuP50,
  };
}

async function runGovernor(stage: Stage, report: Report): Promise<void> {
  stage.engine.set_quality("auto");
  await settle(stage);
  for (const [index, segmentLoad] of loads.entries()) {
    status.textContent = `governor: load ${segmentLoad} (${index + 1} of ${loads.length})`;
    stage.engine.set_load(segmentLoad);
    const result = await segment(stage);
    report.segments.push(result);
    report.checks[`load${segmentLoad}#${index}HeldMs`] = result.quietMs;
  }
}

async function runLevels(stage: Stage, report: Report): Promise<void> {
  stage.engine.set_load(load);
  for (const level of levels) {
    stage.engine.set_quality(level);
    await measure(stage, report, level);
  }
}

async function framesUntilSettled(stage: Stage): Promise<number> {
  for (let frame = 1; frame <= SETTLED_LIMIT_FRAMES; frame += 1) {
    await stage.frame();
    if (stage.engine.settled) {
      return frame;
    }
  }
  return -1;
}

async function runSettled(stage: Stage, report: Report): Promise<void> {
  stage.engine.set_quality("full");
  await settle(stage);
  report.checks.framesUntilSettled = await framesUntilSettled(stage);
  if (stage.kind === "planet") {
    return;
  }
  send(stage.engine, "camera", 0, 2.7, 0.01, 0, 0, 0, 0, 0, -1, 24);
  await stage.frame();
  report.checks.settledAfterCameraMove = stage.engine.settled;
  report.checks.framesUntilSettledAgain = await framesUntilSettled(stage);
  stage.engine.set_quality("medium");
  await stage.frame();
  report.checks.settledAfterLevelChange = stage.engine.settled;
  report.checks.framesUntilSettledAtMedium = await framesUntilSettled(stage);
}

async function runUnbind(stage: Stage, report: Report): Promise<void> {
  stage.engine.set_quality("full");
  await settle(stage);
  const before = readStats(stage.engine);
  report.checks.memoryBefore = before.memoryBytes;
  report.checks.texturesBefore = before.memory.textures ?? Number.NaN;
  if (shots) {
    await shoot(stage, report, "bound");
  }
  for (let face = 0; face < PAGE_SLOTS; face += 1) {
    stage.engine.unbind_texture(16 + face);
  }
  stage.engine.unbind_texture(1);
  await settle(stage);
  const after = readStats(stage.engine);
  report.checks.memoryAfter = after.memoryBytes;
  report.checks.texturesAfter = after.memory.textures ?? Number.NaN;
  if (shots) {
    await shoot(stage, report, "unbound");
  }
}

async function run(): Promise<void> {
  const report: Report = {
    name,
    userAgent: navigator.userAgent,
    pose: "held",
    mode: "levels",
    pixels: [0, 0],
    phases: [],
    segments: [],
    checks: {},
    shots: [],
    errors: [],
    error: null,
  };
  try {
    if (!isPose(poseName)) {
      throw new Error(`pose must be held, open or planet, got ${poseName}`);
    }
    if (!isMode(modeName)) {
      throw new Error(`mode must be levels, governor, settled or unbind, got ${modeName}`);
    }
    report.pose = poseName;
    report.mode = modeName;
    const planet = poseName === "planet";
    const [width, height] = planet ? [1300, 1300] : [3024, 1720];
    canvas.style.width = `${width / 2}px`;
    canvas.style.height = `${height / 2}px`;
    await init();
    const engine = await Engine.create(canvas, { scene: planet ? "planet" : "magazine", transparent: planet, input: false, mounts: DEMO_MOUNTS });
    engine.set_error_callback((text: string) => {
      report.errors.push(text);
    });
    engine.set_fixed_size(width, height);
    if (planet) {
      dressPlanet(engine);
    } else {
      dressMagazine(engine, poseName, await loadPictures("media/"));
    }
    const stage = new Stage(engine, poseName);
    const modes: Record<Mode, () => Promise<void>> = {
      levels: () => runLevels(stage, report),
      governor: () => runGovernor(stage, report),
      settled: () => runSettled(stage, report),
      unbind: () => runUnbind(stage, report),
    };
    await modes[modeName]();
    report.pixels = [canvas.width, canvas.height];
    engine.free();
    status.textContent = "done";
  } catch (error) {
    report.error = message(error);
    status.textContent = report.error;
  }
  await post(`/report?name=${encodeURIComponent(name)}`, JSON.stringify(report, null, 2), "application/json");
}

await run();
