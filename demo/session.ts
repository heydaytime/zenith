import { Engine, type EnginePower } from "zenith-web";

import { DEMO_MOUNTS, FrameClock, message } from "./shared";

export type Settings = {
  fixedSize: [number, number] | null;
  quality: string;
  load: number;
};

const MAX_RECREATIONS = 3;

export function parsePower(text: string | null): EnginePower {
  switch (text ?? "high-performance") {
    case "high-performance":
      return "high-performance";
    case "low-power":
      return "low-power";
    default:
      throw new Error(`power must be high-performance or low-power, got ${text}`);
  }
}

function open(canvas: HTMLCanvasElement, scene: string, power: EnginePower): Promise<Engine> {
  return Engine.create(canvas, { scene, power, mounts: DEMO_MOUNTS });
}

export class Session {
  readonly clock = new FrameClock();
  readonly settings: Settings = {
    fixedSize: null,
    quality: "auto",
    load: 1,
  };
  recreations = 0;
  recreating: Promise<void> | null = null;
  lostMessages: string[] = [];
  onFrame: ((now: number) => void) | null = null;
  onFailure: (text: string) => void = () => {};
  onRecreated: () => void = () => {};

  private constructor(
    public engine: Engine,
    private readonly canvas: HTMLCanvasElement,
    public scene: string,
    readonly power: EnginePower,
  ) {
    this.attach();
  }

  static async open(canvas: HTMLCanvasElement, scene: string, power: EnginePower): Promise<Session> {
    return new Session(await open(canvas, scene, power), canvas, scene, power);
  }

  apply(): void {
    const { engine, settings } = this;
    if (settings.fixedSize === null) {
      engine.clear_fixed_size();
    } else {
      engine.set_fixed_size(settings.fixedSize[0], settings.fixedSize[1]);
    }
    engine.set_quality(settings.quality);
    engine.set_load(settings.load);
  }

  setScene(scene: string): void {
    this.engine.set_scene(scene);
    this.scene = scene;
  }

  private attach(): void {
    const engine = this.engine;
    engine.set_error_callback((text: string) => {
      if (engine !== this.engine) {
        return;
      }
      if (engine.device_lost) {
        this.lostMessages.push(text);
        this.recreating = new Promise<void>((done) => queueMicrotask(() => done())).then(() => this.recreate(text));
      } else {
        this.onFailure(text);
      }
    });
    engine.set_frame_callback((now: number) => {
      this.clock.tick(now);
      this.onFrame?.(now);
    });
  }

  private async recreate(reason: string): Promise<void> {
    this.recreations += 1;
    if (this.recreations > MAX_RECREATIONS) {
      this.onFailure(`the GPU device was lost ${this.recreations} times; last: ${reason}`);
      return;
    }
    this.engine.free();
    try {
      this.engine = await open(this.canvas, this.scene, this.power);
    } catch (error) {
      this.onFailure(`recreating the engine after a device loss failed: ${message(error)}`);
      return;
    }
    this.attach();
    this.apply();
    this.engine.start();
    this.recreating = null;
    this.onRecreated();
  }
}
