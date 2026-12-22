import type { Engine } from "zenith-web";

export const DEMO_MOUNTS: [string, string][] = [["", "assets/"]];

const HOSTED = new Set(["magazine", "library", "diorama"]);

export function drawnAlone(scenes: readonly string[]): string[] {
  return scenes.filter((scene) => !HOSTED.has(scene));
}

export type PassReport = { name: string; ms: number; p50: number; p95: number };

export type StatsReport = {
  fps: number;
  intervalP50: number;
  intervalP95: number;
  intervalP99: number;
  intervalMean: number;
  cpuMs: number;
  cpuP50: number;
  cpuP95: number;
  gpuMs: number;
  gpuP50: number;
  gpuP95: number;
  gpuSamples: number;
  gpuTiming: boolean;
  passes: PassReport[];
  drawCalls: number;
  triangles: number;
  memoryBytes: number;
  memory: Record<string, number>;
  renderScale: number;
  quality: string;
  qualityMode: string;
  refreshHz: number;
  budgetMs: number;
  load: number;
  width: number;
  height: number;
  frames: number;
  scene: string;
  adapter: string;
  features: string[];
};

export type AdapterReport = { vendor: string; architecture: string; device: string; description: string };

export function requireElement<T extends HTMLElement>(id: string, kind: new () => T): T {
  const found = document.getElementById(id);
  if (!(found instanceof kind)) {
    throw new Error(`#${id} is missing or is not a ${kind.name}`);
  }
  return found;
}

export function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export async function browserAdapter(): Promise<AdapterReport | null> {
  if (!("gpu" in navigator)) {
    return null;
  }
  const adapter = await navigator.gpu.requestAdapter({ powerPreference: "high-performance" });
  if (adapter === null) {
    return null;
  }
  const { vendor, architecture, device, description } = adapter.info;
  return { vendor, architecture, device, description };
}

export function nextFrame(): Promise<number> {
  return new Promise((done) => requestAnimationFrame(done));
}

export function adapterLabel(adapter: AdapterReport | null): string {
  if (adapter === null) {
    return "";
  }
  return [adapter.vendor, adapter.architecture, adapter.device, adapter.description]
    .filter((part, index, all) => part.length > 0 && all.indexOf(part) === index)
    .join(" / ");
}

export function browserLabel(): string {
  const agent = navigator.userAgent;
  const chrome = /Chrome\/(\d+)/.exec(agent);
  if (chrome !== null) {
    return `Chrome ${chrome[1] ?? ""}`;
  }
  const firefox = /Firefox\/(\d+)/.exec(agent);
  if (firefox !== null) {
    return `Firefox ${firefox[1] ?? ""}`;
  }
  const safari = /Version\/(\d+(?:\.\d+)?).*Safari/.exec(agent);
  if (safari !== null) {
    return `Safari ${safari[1] ?? ""}`;
  }
  return "";
}

export function readStats(engine: Engine): StatsReport {
  const stats = engine.stats();
  try {
    const names = stats.pass_names;
    const means = stats.pass_ms;
    const p50 = stats.pass_p50;
    const p95 = stats.pass_p95;
    const memoryNames = stats.memory_names;
    const memoryBytes = stats.memory_category_bytes;
    const memory: Record<string, number> = {};
    memoryNames.forEach((name, index) => {
      memory[name] = memoryBytes[index] ?? Number.NaN;
    });
    return {
      fps: stats.fps,
      intervalP50: stats.interval_p50,
      intervalP95: stats.interval_p95,
      intervalP99: stats.interval_p99,
      intervalMean: stats.interval_mean,
      cpuMs: stats.cpu_ms,
      cpuP50: stats.cpu_p50,
      cpuP95: stats.cpu_p95,
      gpuMs: stats.gpu_ms,
      gpuP50: stats.gpu_p50,
      gpuP95: stats.gpu_p95,
      gpuSamples: stats.gpu_samples,
      gpuTiming: stats.gpu_timing,
      passes: names.map((name, index) => ({
        name,
        ms: means[index] ?? Number.NaN,
        p50: p50[index] ?? Number.NaN,
        p95: p95[index] ?? Number.NaN,
      })),
      drawCalls: stats.draw_calls,
      triangles: stats.triangles,
      memoryBytes: stats.memory_bytes,
      memory,
      renderScale: stats.render_scale,
      quality: stats.quality,
      qualityMode: stats.quality_mode,
      refreshHz: stats.refresh_hz,
      budgetMs: stats.budget_ms,
      load: stats.load,
      width: stats.width,
      height: stats.height,
      frames: stats.frames,
      scene: stats.scene,
      adapter: stats.adapter,
      features: stats.features,
    };
  } finally {
    stats.free();
  }
}

export async function post(path: string, body: Blob | string, type: string): Promise<void> {
  const response = await fetch(path, { method: "POST", headers: { "content-type": type }, body });
  if (!response.ok) {
    throw new Error(`POST ${path} answered ${response.status}: ${await response.text()}`);
  }
}

export function leaveIfAsked(): void {
  if (new URLSearchParams(location.search).get("exit") === "1") {
    location.replace("about:blank");
  }
}

export function parseCommands(text: string): [string, Float32Array][] {
  return text
    .split(";")
    .filter((entry) => entry.length > 0)
    .map((entry): [string, Float32Array] => {
      const [name = "", list = ""] = entry.split(":");
      const values = list
        .split(",")
        .filter((item) => item.length > 0)
        .map(Number);
      return [name, Float32Array.from(values)];
    });
}

export function parseSize(text: string | null): [number, number] | null {
  if (text === null) {
    return null;
  }
  const match = /^(\d+)x(\d+)$/.exec(text);
  const width = Number(match?.[1]);
  const height = Number(match?.[2]);
  if (!(width > 0 && height > 0)) {
    throw new Error(`size must be WxH, got ${text}`);
  }
  return [width, height];
}

export function percentile(values: readonly number[], share: number): number {
  if (values.length === 0) {
    return Number.NaN;
  }
  const sorted = [...values].sort((a, b) => a - b);
  const rank = Math.min(sorted.length - 1, Math.round(share * (sorted.length - 1)));
  return sorted[rank] ?? Number.NaN;
}

export class FrameClock {
  private waiters: { until: number; done: (now: number) => void }[] = [];
  private listeners: ((now: number) => void)[] = [];
  now = 0;

  tick(now: number): void {
    this.now = now;
    for (const listener of this.listeners) {
      listener(now);
    }
    const due = this.waiters.filter((waiter) => waiter.until <= now);
    this.waiters = this.waiters.filter((waiter) => waiter.until > now);
    for (const waiter of due) {
      waiter.done(now);
    }
  }

  on(listener: (now: number) => void): () => void {
    this.listeners.push(listener);
    return () => {
      this.listeners = this.listeners.filter((entry) => entry !== listener);
    };
  }

  until(time: number): Promise<number> {
    return new Promise((done) => {
      this.waiters.push({ until: time, done });
    });
  }

  after(ms: number): Promise<number> {
    return this.until(performance.now() + ms);
  }

  next(): Promise<number> {
    return this.until(performance.now());
  }
}
