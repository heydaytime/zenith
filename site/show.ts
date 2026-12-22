import type { Engine } from "zenith-web";

export type Command = readonly [name: string, ...values: number[]];
export type View = { readonly name: string; readonly commands: readonly Command[] };

export type Driver = {
  tick(now: number): void;
  close(): void;
};

export type Show = {
  readonly id: string;
  readonly scene: string;
  readonly picture: string;
  readonly name: string;
  readonly line: string;
  readonly hint: string;
  readonly ground: string;
  readonly ink: "light" | "dark";
  readonly transparent: boolean;
  readonly opening: readonly Command[];
  readonly views: readonly View[];
  readonly drive: ((engine: Engine, canvas: HTMLCanvasElement) => Promise<Driver>) | null;
};

export function send(engine: Engine, [name, ...values]: Command): void {
  engine.command(name, Float32Array.from(values));
}

export function sendAll(engine: Engine, commands: readonly Command[]): void {
  for (const command of commands) {
    send(engine, command);
  }
}

export function surface(width: number, height: number): [OffscreenCanvas, OffscreenCanvasRenderingContext2D] {
  const canvas = new OffscreenCanvas(width, height);
  const context = canvas.getContext("2d");
  if (context === null) {
    throw new Error("this browser gave no 2d context for a print");
  }
  return [canvas, context];
}

export function seeded(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 4294967296;
  };
}

export function calm(): boolean {
  return matchMedia("(prefers-reduced-motion: reduce)").matches;
}
