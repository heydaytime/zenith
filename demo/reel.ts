import { HUD_MODES, type Caption, type Hud, type HudMode } from "./hud";
import { isRecord } from "./shared";
import type { Session } from "./session";

type SceneStep = { at: number; kind: "scene"; scene: string; optional: boolean };

type Step =
  | SceneStep
  | { at: number; kind: "command"; name: string; values: number[] }
  | { at: number; kind: "drag"; dx: number; dy: number; seconds: number }
  | { at: number; kind: "wheel"; pixels: number; seconds: number }
  | { at: number; kind: "caption"; caption: Caption | null }
  | { at: number; kind: "title"; title: Caption | null }
  | { at: number; kind: "fade"; seconds: number }
  | { at: number; kind: "hud"; mode: HudMode }
  | { at: number; kind: "legend"; visible: boolean };

export type Reel = { name: string; size: [number, number] | null; seconds: number; steps: Step[] };

export type ReelLog = { at: number; step: string; outcome: string };

function numbers(value: unknown, length: number, where: string): number[] {
  if (!Array.isArray(value) || value.length !== length || !value.every((item) => typeof item === "number")) {
    throw new Error(`${where} must be an array of ${length} numbers`);
  }
  return value.map(Number);
}

function pair(value: unknown, where: string): Caption | null {
  if (value === null) {
    return null;
  }
  if (!Array.isArray(value) || value.length !== 2 || typeof value[0] !== "string" || typeof value[1] !== "string") {
    throw new Error(`${where} must be [title, detail] or null`);
  }
  return { title: value[0], detail: value[1] };
}

function step(value: unknown, where: string): Step {
  if (!isRecord(value) || typeof value["at"] !== "number") {
    throw new Error(`${where} must be an object with a numeric "at"`);
  }
  const at = value["at"];
  if (typeof value["scene"] === "string") {
    return { at, kind: "scene", scene: value["scene"], optional: value["optional"] === true };
  }
  if (typeof value["command"] === "string") {
    const values = value["values"] ?? [];
    if (!Array.isArray(values) || !values.every((item) => typeof item === "number")) {
      throw new Error(`${where}.values must be an array of numbers`);
    }
    return { at, kind: "command", name: value["command"], values: values.map(Number) };
  }
  if ("drag" in value) {
    const [dx = 0, dy = 0, seconds = 0] = numbers(value["drag"], 3, `${where}.drag`);
    return { at, kind: "drag", dx, dy, seconds };
  }
  if ("wheel" in value) {
    const [pixels = 0, seconds = 0] = numbers(value["wheel"], 2, `${where}.wheel`);
    return { at, kind: "wheel", pixels, seconds };
  }
  if ("caption" in value) {
    return { at, kind: "caption", caption: pair(value["caption"], `${where}.caption`) };
  }
  if ("title" in value) {
    return { at, kind: "title", title: pair(value["title"], `${where}.title`) };
  }
  if (typeof value["fade"] === "number") {
    return { at, kind: "fade", seconds: value["fade"] };
  }
  if ("hud" in value) {
    const mode = HUD_MODES.find((candidate) => candidate === value["hud"]);
    if (mode === undefined) {
      throw new Error(`${where}.hud must be one of ${HUD_MODES.join(", ")}`);
    }
    return { at, kind: "hud", mode };
  }
  if (typeof value["legend"] === "boolean") {
    return { at, kind: "legend", visible: value["legend"] };
  }
  throw new Error(`${where} has no known action (scene, command, drag, wheel, caption, title, fade, hud, legend)`);
}

export async function loadReel(name: string): Promise<Reel> {
  const response = await fetch("reels.json");
  if (!response.ok) {
    throw new Error(`reels.json answered ${response.status}`);
  }
  const all: unknown = await response.json();
  if (!isRecord(all)) {
    throw new Error("reels.json must be an object of reels");
  }
  const reel = all[name];
  if (!isRecord(reel)) {
    throw new Error(`reels.json has no reel ${name}; it has ${Object.keys(all).join(", ")}`);
  }
  const seconds = reel["seconds"];
  if (typeof seconds !== "number" || !(seconds > 0)) {
    throw new Error(`reel ${name} needs a positive "seconds"`);
  }
  const size = reel["size"] === undefined ? null : numbers(reel["size"], 2, `reel ${name}.size`);
  return {
    name,
    size: size === null ? null : [size[0] ?? 0, size[1] ?? 0],
    seconds,
    steps: parseSteps(reel["steps"], `reel ${name}`),
  };
}

export function parseSteps(value: unknown, where: string): Step[] {
  if (!Array.isArray(value)) {
    throw new Error(`${where} needs a steps array`);
  }
  return value.map((entry, index) => step(entry, `${where} step ${index}`)).sort((a, b) => a.at - b.at);
}

type Gesture = { start: number; end: number; progress: number; apply: (from: number, to: number) => void; finish: () => void };

type Cut = { phase: "out"; scene: SceneStep } | { phase: "hold"; frames: number; seconds: number };

const POINTER_ID = 41;
const FADE_OUT_SECONDS = 0.45;
const FADE_IN_SECONDS = 0.7;
const HOLD_FRAMES = 3;
const READY_TIMEOUT_SECONDS = 30;

export class ReelPlayer {
  private last: number | null = null;
  private time = 0;
  private next = 0;
  private gestures: Gesture[] = [];
  private cut: Cut | null = null;
  private veil: number;
  private veilTarget: number;
  private veilRate = 0;
  readonly log: ReelLog[] = [];

  constructor(
    readonly reel: Reel,
    private readonly session: Session,
    private readonly canvas: HTMLCanvasElement,
    private readonly hud: Hud,
  ) {
    this.veil = reel.steps.some((entry) => entry.kind === "scene") ? 1 : 0;
    this.veilTarget = this.veil;
    hud.setVeil(this.veil);
  }

  get started(): boolean {
    return this.last !== null;
  }

  advance(now: number): boolean {
    const delta = this.last === null ? 0 : (now - this.last) / 1000;
    this.last = now;
    this.advanceCut(delta);
    const reach = this.veilRate * delta;
    this.veil = this.veil < this.veilTarget ? Math.min(this.veilTarget, this.veil + reach) : Math.max(this.veilTarget, this.veil - reach);
    this.hud.setVeil(this.veil);
    const time = this.time;
    while (this.cut?.phase !== "out" && this.next < this.reel.steps.length) {
      const current = this.reel.steps[this.next];
      if (current === undefined || current.at > time) {
        break;
      }
      this.next += 1;
      if (current.kind === "scene") {
        this.cut = { phase: "out", scene: current };
        this.fadeTo(1, FADE_OUT_SECONDS);
      } else {
        this.log.push({ at: time, step: current.kind, outcome: this.run(current, time) });
      }
    }
    this.gestures = this.gestures.filter((gesture) => {
      const progress = Math.min(1, Math.max(0, (time - gesture.start) / Math.max(1e-6, gesture.end - gesture.start)));
      if (progress > gesture.progress) {
        gesture.apply(gesture.progress, progress);
        gesture.progress = progress;
      }
      if (progress >= 1) {
        gesture.finish();
        return false;
      }
      return true;
    });
    return this.cut === null && time >= this.reel.seconds && this.gestures.length === 0;
  }

  private advanceCut(delta: number): void {
    const cut = this.cut;
    if (cut === null) {
      this.time += delta;
    } else if (cut.phase === "hold") {
      cut.frames += 1;
      cut.seconds += delta;
      if (cut.frames >= HOLD_FRAMES && this.session.engine.ready) {
        this.cut = null;
        this.fadeTo(0, FADE_IN_SECONDS);
      } else if (cut.seconds > READY_TIMEOUT_SECONDS) {
        throw new Error(`scene ${this.session.scene} was not ready after ${READY_TIMEOUT_SECONDS} s`);
      }
    } else if (this.veil >= 1) {
      this.log.push({ at: this.time, step: "scene", outcome: this.enter(cut.scene) });
      this.cut = { phase: "hold", frames: 0, seconds: 0 };
    }
  }

  private fadeTo(target: number, seconds: number): void {
    this.veilTarget = target;
    this.veilRate = 1 / Math.max(1e-3, seconds);
  }

  private enter(scene: SceneStep): string {
    if (!this.session.engine.scenes.includes(scene.scene)) {
      if (scene.optional) {
        return `skipped: ${scene.scene} is not in this build`;
      }
      throw new Error(`reel ${this.reel.name} needs scene ${scene.scene}, which this build lacks`);
    }
    this.session.setScene(scene.scene);
    return scene.scene;
  }

  private center(): [number, number] {
    const rect = this.canvas.getBoundingClientRect();
    return [rect.left + rect.width / 2, rect.top + rect.height / 2];
  }

  private pointer(type: string, x: number, y: number, buttons: number): void {
    this.canvas.dispatchEvent(
      new PointerEvent(type, {
        pointerId: POINTER_ID,
        pointerType: "mouse",
        isPrimary: true,
        clientX: x,
        clientY: y,
        button: 0,
        buttons,
        bubbles: true,
        cancelable: true,
      }),
    );
  }

  private run(current: Exclude<Step, SceneStep>, time: number): string {
    switch (current.kind) {
      case "command":
        this.session.engine.command(current.name, Float32Array.from(current.values));
        return current.name;
      case "drag": {
        const [x, y] = this.center();
        this.pointer("pointerdown", x, y, 1);
        this.gestures.push({
          start: time,
          end: time + current.seconds,
          progress: 0,
          apply: (_from, to) => this.pointer("pointermove", x + current.dx * to, y + current.dy * to, 1),
          finish: () => this.pointer("pointerup", x + current.dx, y + current.dy, 0),
        });
        return `${current.dx},${current.dy}`;
      }
      case "wheel": {
        const [x, y] = this.center();
        this.gestures.push({
          start: time,
          end: time + current.seconds,
          progress: 0,
          apply: (from, to) =>
            this.canvas.dispatchEvent(
              new WheelEvent("wheel", { deltaY: current.pixels * (to - from), clientX: x, clientY: y, bubbles: true, cancelable: true }),
            ),
          finish: () => {},
        });
        return `${current.pixels}`;
      }
      case "caption":
        this.hud.setCaption(current.caption);
        return current.caption?.title ?? "cleared";
      case "title":
        this.hud.setTitle(current.title);
        return current.title?.title ?? "cleared";
      case "fade":
        this.fadeTo(1, current.seconds);
        return `${current.seconds}`;
      case "hud":
        this.hud.mode = current.mode;
        return current.mode;
      case "legend":
        this.hud.legendVisible = current.visible;
        return String(current.visible);
    }
  }
}
