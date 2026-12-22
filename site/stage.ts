import { Engine } from "zenith-web";

import { type Command, type Driver, type Show, sendAll } from "./show";

const MOUNTS: [string, string][] = [["", "assets/"]];
const FADE_MS = 260;

export type Reading = { fps: number; gpuMs: number | null; width: number; height: number };

function pause(ms: number): Promise<void> {
  return new Promise((done) => setTimeout(done, ms));
}

export class Stage {
  readonly canvas: HTMLCanvasElement;
  private driver: Driver | null = null;
  private frame = 0;
  private closed = false;

  private constructor(
    readonly show: Show,
    private readonly engine: Engine,
    canvas: HTMLCanvasElement,
    private readonly failed: (text: string) => void,
  ) {
    this.canvas = canvas;
  }

  static async open(show: Show, room: HTMLElement, failed: (text: string) => void): Promise<Stage> {
    const canvas = document.createElement("canvas");
    canvas.setAttribute("aria-label", `${show.name}. ${show.line}`);
    canvas.tabIndex = 0;
    room.append(canvas);
    try {
      const engine = await Engine.create(canvas, {
        scene: show.scene,
        mounts: MOUNTS,
        transparent: show.transparent,
        input: show.drive === null,
      });
      engine.set_error_callback(failed);
      const stage = new Stage(show, engine, canvas, failed);
      sendAll(engine, show.opening);
      stage.driver = (await show.drive?.(engine, canvas)) ?? null;
      stage.frame = requestAnimationFrame((now) => stage.draw(now));
      return stage;
    } catch (error) {
      canvas.remove();
      throw error;
    }
  }

  private draw(now: number): void {
    if (this.closed) {
      return;
    }
    this.frame = requestAnimationFrame((next) => this.draw(next));
    try {
      this.driver?.tick(now);
      this.engine.frame(now);
      if (this.engine.presentable) {
        this.canvas.classList.add("shown");
      }
    } catch (error) {
      cancelAnimationFrame(this.frame);
      this.failed(error instanceof Error ? error.message : String(error));
    }
  }

  send(commands: readonly Command[]): void {
    sendAll(this.engine, commands);
  }

  read(): Reading {
    const stats = this.engine.stats();
    try {
      return { fps: stats.fps, gpuMs: stats.gpu_timing ? stats.gpu_ms : null, width: stats.width, height: stats.height };
    } finally {
      stats.free();
    }
  }

  async close(): Promise<void> {
    this.canvas.classList.remove("shown");
    await pause(FADE_MS);
    this.closed = true;
    cancelAnimationFrame(this.frame);
    this.driver?.close();
    this.engine.free();
    this.canvas.remove();
  }
}
