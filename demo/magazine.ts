import init, { Engine } from "zenith-web";

import { Magazine, THICKNESS, WIDTH, bindPrints } from "../site/shows/magazine";
import { loadPictures } from "../site/shows/magazine-prints";
import type { Point } from "../site/shows/leafing";
import { surface } from "../site/show";
import { DEMO_MOUNTS, type StatsReport, message, post, readStats, requireElement } from "./shared";

const QUIET_FRAMES = 30;
const SETTLE_LIMIT_FRAMES = 1800;

type Phase = { name: string; frames: number; stats: StatsReport };
type Report = {
  name: string;
  userAgent: string;
  pixels: [number, number];
  phases: Phase[];
  shots: string[];
  picks: Record<string, number[]>;
  errors: string[];
  error: string | null;
};

const canvas = requireElement("zenith", HTMLCanvasElement);
const status = requireElement("status", HTMLPreElement);
const params = new URLSearchParams(location.search);
const name = params.get("name") ?? "magazine";

type Waiter = () => void;

class Loop {
  private frameWaiters: Waiter[] = [];
  private shotWaiter: ((blob: Promise<Blob>) => void) | null = null;

  constructor(
    private readonly engine: Engine,
    private readonly magazine: Magazine,
  ) {
    requestAnimationFrame((now) => this.run(now));
  }

  frame(): Promise<void> {
    return new Promise((done) => this.frameWaiters.push(done));
  }

  async frames(count: number): Promise<void> {
    for (let index = 0; index < count; index += 1) {
      await this.frame();
    }
  }

  snapshot(): Promise<Blob> {
    return new Promise((resolve, reject) => {
      this.shotWaiter = (blob) => {
        void blob.then(resolve, reject);
      };
    });
  }

  private run(now: number): void {
    requestAnimationFrame((next) => this.run(next));
    this.magazine.tick(now);
    this.engine.frame(now);
    const shot = this.shotWaiter;
    this.shotWaiter = null;
    if (shot !== null) {
      shot(capture());
    }
    const waiters = this.frameWaiters;
    this.frameWaiters = [];
    for (const waiter of waiters) {
      waiter();
    }
  }
}

function capture(): Promise<Blob> {
  const [copy, c] = surface(canvas.width, canvas.height);
  c.drawImage(canvas, 0, 0);
  return copy.convertToBlob({ type: "image/png" });
}

function pointer(type: string, at: Point): PointerEvent {
  const rect = canvas.getBoundingClientRect();
  return new PointerEvent(type, {
    clientX: rect.left + at[0],
    clientY: rect.top + at[1],
    pointerId: 1,
    bubbles: true,
    isPrimary: true,
    buttons: type === "pointerup" ? 0 : 1,
  });
}

async function script(engine: Engine, magazine: Magazine, loop: Loop, report: Report): Promise<void> {
  const settle = async (label: string): Promise<void> => {
    let quiet = 0;
    for (let frame = 0; frame < SETTLE_LIMIT_FRAMES; frame += 1) {
      await loop.frame();
      quiet = engine.ready && magazine.leafing.settled && (magazine.mode === "hand" || magazine.mode === "table") ? quiet + 1 : 0;
      if (quiet >= QUIET_FRAMES) {
        return;
      }
    }
    throw new Error(`${label} did not settle within ${SETTLE_LIMIT_FRAMES} frames`);
  };
  const shoot = async (label: string): Promise<void> => {
    const blob = await loop.snapshot();
    const shotName = `${name}-${label}`;
    await post(`/shot?name=${encodeURIComponent(shotName)}`, blob, "image/png");
    report.shots.push(shotName);
  };
  const drag = async (from: Point, to: Point, steps: number, midway: (step: number) => Promise<void>): Promise<void> => {
    canvas.dispatchEvent(pointer("pointerdown", from));
    for (let step = 1; step <= steps; step += 1) {
      const t = step / steps;
      window.dispatchEvent(pointer("pointermove", [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]));
      await loop.frame();
      await midway(step);
    }
    window.dispatchEvent(pointer("pointerup", to));
  };
  const timed = async (label: string, frames: number, each: (frame: number) => void): Promise<void> => {
    engine.reset_stats();
    for (let frame = 0; frame < frames; frame += 1) {
      each(frame);
      await loop.frame();
    }
    report.phases.push({ name: label, frames, stats: readStats(engine) });
  };
  const width = canvas.clientWidth;
  const height = canvas.clientHeight;
  status.textContent = "settling in hand";
  await settle("the held book");
  await shoot("held");
  await drag([width * 0.5, height * 0.5], [width * 0.45, height * 0.53], 30, async () => {});
  await settle("the turned book");
  await shoot("turned-in-hand");
  canvas.dispatchEvent(pointer("pointerdown", [width * 0.5, height * 0.5]));
  canvas.dispatchEvent(pointer("pointerup", [width * 0.5, height * 0.5]));
  status.textContent = "laying down";
  await settle("the opened book");
  await shoot("open");
  const corner = magazine.pixels(magazine.project(0.5 * WIDTH - 0.06, -0.32, THICKNESS / 2));
  const across = magazine.pixels(magazine.project(-1.5 * WIDTH + 0.06, -0.32, THICKNESS / 2));
  report.picks.corner = magazine.pickAt((corner[0] / width) * 2 - 1, 1 - (corner[1] / height) * 2);
  await drag(corner, across, 48, async (step) => {
    if (step === 18) {
      await shoot("peel");
    }
  });
  await settle("the dragged page");
  await shoot("turned-page");
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight" }));
  await loop.frames(9);
  await shoot("flip");
  await settle("the keyed page");
  await shoot("spread");
  await timed("still", 180, () => {});
  await timed("leafing", 360, (frame) => {
    if (frame % 30 === 0) {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: frame % 120 < 60 ? "ArrowRight" : "ArrowLeft" }));
    }
  });
  await settle("the leafed book");
  await shoot("leafed");
}

async function run(): Promise<void> {
  const report: Report = {
    name,
    userAgent: navigator.userAgent,
    pixels: [canvas.width, canvas.height],
    phases: [],
    shots: [],
    picks: {},
    errors: [],
    error: null,
  };
  const auto = params.get("auto") === "1";
  try {
    await init();
    const engine = await Engine.create(canvas, { scene: "magazine", mounts: DEMO_MOUNTS, input: false });
    engine.set_error_callback((text: string) => {
      report.errors.push(text);
    });
    bindPrints(engine, await loadPictures("media/"));
    const magazine = new Magazine(engine, canvas, false);
    const loop = new Loop(engine, magazine);
    status.textContent = "drag to turn the magazine, click or Enter to lay it down, drag a page or use the arrow keys";
    if (auto) {
      await script(engine, magazine, loop, report);
      report.pixels = [canvas.width, canvas.height];
      status.textContent = "done";
    }
  } catch (error) {
    report.error = message(error);
    status.textContent = report.error;
  }
  if (auto) {
    await post(`/report?name=${encodeURIComponent(name)}`, JSON.stringify(report, null, 2), "application/json");
  }
}

await run();
