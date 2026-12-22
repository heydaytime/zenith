import type { Engine } from "zenith-web";

import { type Driver, calm, send } from "../show";
import { type Grab, type Point, Leafing, alongSpread } from "./leafing";
import { type Pictures, back, contents, cover, loadPictures, pages, spine } from "./magazine-prints";

export const LEAVES = 12;
export const WIDTH = 0.75;
export const THICKNESS = 0.0825;

const LAY_SECONDS = 1.3;
const SHOWN_SECONDS = 1.8;
const CLICK_PIXELS = 5;
const TURN_PER_PIXEL = 0.006;
const PITCH_LIMIT = 1.2;
const SPREAD_ASPECT = 1.62;
const FIRST_LEAF_SLOT = 16;

type Vec3 = [number, number, number];
type Quat = [number, number, number, number];
type Pose = { position: Vec3; eye: Vec3; target: Vec3; fov: number };
type Mode = "hand" | "laying" | "table" | "lifting";
type Press = { x: number; y: number; lastX: number; lastY: number; moved: boolean; forward: boolean };

const FACING_THE_EYE = -1.05;
const HELD: Pose = { position: [0, 0.55, 0], eye: [0, 2.75, 1.28], target: [0, 0.55, 0.02], fov: 28 };
const LAID: Pose = { position: [WIDTH / 2, THICKNESS / 2, 0], eye: [0, 2.25, 1.3], target: [0, 0, 0.04], fov: 28 };

function axisAngle(x: number, y: number, z: number, angle: number): Quat {
  const sin = Math.sin(angle / 2);
  return [x * sin, y * sin, z * sin, Math.cos(angle / 2)];
}

function multiply(a: Quat, b: Quat): Quat {
  const [ax, ay, az, aw] = a;
  const [bx, by, bz, bw] = b;
  return [
    aw * bx + ax * bw + ay * bz - az * by,
    aw * by - ax * bz + ay * bw + az * bx,
    aw * bz + ax * by - ay * bx + az * bw,
    aw * bw - ax * bx - ay * by - az * bz,
  ];
}

function slerp(a: Quat, b: Quat, t: number): Quat {
  const cosine = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
  const sign = cosine < 0 ? -1 : 1;
  const angle = Math.acos(Math.min(1, cosine * sign));
  const sin = Math.sin(angle);
  const wa = sin < 1.0e-5 ? 1 - t : Math.sin((1 - t) * angle) / sin;
  const wb = (sin < 1.0e-5 ? t : Math.sin(t * angle) / sin) * sign;
  return [wa * a[0] + wb * b[0], wa * a[1] + wb * b[1], wa * a[2] + wb * b[2], wa * a[3] + wb * b[3]];
}

function mix(a: Vec3, b: Vec3, t: number): Vec3 {
  return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
}

function away(from: Vec3, target: Vec3, distance: number): Vec3 {
  return [
    target[0] + (from[0] - target[0]) * distance,
    target[1] + (from[1] - target[1]) * distance,
    target[2] + (from[2] - target[2]) * distance,
  ];
}

function light(engine: Engine): void {
  send(engine, ["key", 1.25, 0.9]);
  send(engine, ["fill", 3]);
  send(engine, ["kicker", 0.8]);
  send(engine, ["env", 1.2, 140]);
  send(engine, ["table", 0.2, 0.23, 0.25]);
  send(engine, ["focus", 8]);
}

export function bindPrints(engine: Engine, pictures: Pictures): void {
  const printed = pages(pictures);
  engine.print(0, cover(pictures));
  engine.print(1, contents());
  engine.print(2, spine());
  engine.print(3, back(pictures));
  for (let face = 0; face < 2 * LEAVES; face += 1) {
    const print = printed[face % printed.length];
    if (print !== undefined) {
      engine.print(FIRST_LEAF_SLOT + face, print);
    }
  }
}

export class Magazine implements Driver {
  readonly leafing = new Leafing(LEAVES, false);
  mode: Mode = "hand";
  private yaw = 0.42;
  private pitch = 0.12;
  private lay = 0;
  private last = 0;
  private shown = 0;
  private grab: Grab | null = null;
  private press: Press | null = null;
  private readonly listening = new AbortController();
  private readonly pick = new Float32Array(5);
  private readonly point = new Float32Array(3);
  private readonly pose = new Float32Array(8);
  private readonly camera = new Float32Array(7);

  constructor(
    private readonly engine: Engine,
    private readonly canvas: HTMLCanvasElement,
    private readonly opensItself: boolean,
  ) {
    send(engine, ["leaves", LEAVES]);
    light(engine);
    const { signal } = this.listening;
    canvas.addEventListener("pointerdown", (event) => this.down(event), { signal });
    window.addEventListener("pointermove", (event) => this.move(event), { signal });
    window.addEventListener("pointerup", (event) => this.up(event), { signal });
    window.addEventListener("pointercancel", (event) => this.up(event), { signal });
    window.addEventListener("keydown", (event) => this.key(event), { signal });
  }

  close(): void {
    this.listening.abort();
  }

  tick(now: number): void {
    const seconds = this.last === 0 ? 0 : (now - this.last) / 1000;
    this.last = now;
    if (this.mode === "laying") {
      this.lay = Math.min(1, this.lay + seconds / LAY_SECONDS);
      if (this.lay === 1) {
        this.mode = "table";
        this.leafing.turn(1);
      }
    } else if (this.mode === "lifting" && this.leafing.settled) {
      this.lay = Math.max(0, this.lay - seconds / LAY_SECONDS);
      if (this.lay === 0) {
        this.mode = "hand";
      }
    } else if (this.mode === "hand" && this.opensItself && this.press === null && this.engine.ready) {
      this.shown += seconds;
      if (this.shown > SHOWN_SECONDS) {
        this.shown = Number.NEGATIVE_INFINITY;
        this.layDown();
      }
    }
    this.leafing.step(seconds);
    for (const { command, values } of this.leafing.drain()) {
      this.engine.command(command, Float32Array.from(values));
    }
    this.stage();
  }

  layDown(): void {
    if (this.mode === "hand") {
      this.mode = "laying";
    }
  }

  pickUp(): void {
    if (this.mode === "table") {
      this.leafing.closeAll();
      this.mode = "lifting";
    }
  }

  pickAt(x: number, y: number): number[] {
    this.pick.set([x, y, 0, 0, 0]);
    this.engine.query("pick", this.pick);
    return Array.from(this.pick);
  }

  project(x: number, y: number, z: number): Point {
    this.point.set([x, y, z]);
    this.engine.query("project", this.point);
    return [this.point[0] ?? 0, this.point[1] ?? 0];
  }

  pixels(point: Point): Point {
    return [((point[0] + 1) / 2) * this.canvas.clientWidth, ((1 - point[1]) / 2) * this.canvas.clientHeight];
  }

  private stage(): void {
    const t = this.lay * this.lay * (3 - 2 * this.lay);
    const held = multiply(axisAngle(1, 0, 0, FACING_THE_EYE), multiply(axisAngle(0, 1, 0, this.yaw), axisAngle(1, 0, 0, this.pitch)));
    const rotation = slerp(held, axisAngle(1, 0, 0, -Math.PI / 2), t);
    const position = mix(HELD.position, LAID.position, t);
    position[1] += Math.sin(Math.PI * t) * 0.12;
    this.pose.set([...position, ...rotation, 1]);
    this.engine.command("book", this.pose);
    const aspect = this.canvas.clientWidth / Math.max(1, this.canvas.clientHeight);
    const target = mix(HELD.target, LAID.target, t);
    const eye = away(mix(HELD.eye, LAID.eye, t), target, 1 + t * Math.max(0, SPREAD_ASPECT / aspect - 1));
    this.camera.set([...eye, ...target, HELD.fov + (LAID.fov - HELD.fov) * t]);
    this.engine.command("camera", this.camera);
  }

  private ndc(event: PointerEvent): Point {
    const rect = this.canvas.getBoundingClientRect();
    return [((event.clientX - rect.left) / rect.width) * 2 - 1, 1 - ((event.clientY - rect.top) / rect.height) * 2];
  }

  private down(event: PointerEvent): void {
    this.press = { x: event.clientX, y: event.clientY, lastX: event.clientX, lastY: event.clientY, moved: false, forward: true };
    if (this.mode !== "table") {
      return;
    }
    const [x, y] = this.ndc(event);
    const [part = 0, leaf = -1, u = 0, v = 0] = this.pickAt(x, y);
    this.grab = this.leafing.grab({ part, leaf, u, v });
    if (this.grab !== null) {
      this.press.forward = !this.leafing.isTurned(this.grab.sheet);
      event.preventDefault();
    }
  }

  private move(event: PointerEvent): void {
    const press = this.press;
    if (press === null) {
      return;
    }
    press.moved ||= Math.hypot(event.clientX - press.x, event.clientY - press.y) > CLICK_PIXELS;
    const dx = event.clientX - press.lastX;
    const dy = event.clientY - press.lastY;
    press.lastX = event.clientX;
    press.lastY = event.clientY;
    if (this.grab !== null) {
      const row = 0.5 - this.grab.across;
      const along = alongSpread(
        this.pixels(this.ndc(event)),
        this.pixels(this.project(-1.5 * WIDTH, row, 0)),
        this.pixels(this.project(-0.5 * WIDTH, row, 0)),
        this.pixels(this.project(0.5 * WIDTH, row, 0)),
      );
      this.leafing.follow(this.grab, along, event.timeStamp);
    } else if (this.mode === "hand") {
      this.yaw += dx * TURN_PER_PIXEL;
      this.pitch = Math.max(-PITCH_LIMIT, Math.min(PITCH_LIMIT, this.pitch + dy * TURN_PER_PIXEL));
    }
  }

  private up(event: PointerEvent): void {
    const press = this.press;
    this.press = null;
    if (this.grab !== null) {
      this.leafing.release(this.grab, press?.moved === false ? press.forward : null);
      this.grab = null;
    } else if (press !== null && !press.moved && event.target === this.canvas) {
      this.layDown();
    }
  }

  private key(event: KeyboardEvent): void {
    if (event.key === "ArrowRight" && this.mode === "table") {
      this.leafing.turn(1);
    } else if (event.key === "ArrowLeft" && this.mode === "table") {
      this.leafing.turn(-1);
    } else if (event.key === "Enter" && event.target === document.body) {
      if (this.mode === "hand") {
        this.layDown();
      } else {
        this.pickUp();
      }
    } else {
      return;
    }
    event.preventDefault();
  }
}

export async function driveMagazine(engine: Engine, canvas: HTMLCanvasElement): Promise<Driver> {
  bindPrints(engine, await loadPictures("media/"));
  return new Magazine(engine, canvas, !calm());
}
