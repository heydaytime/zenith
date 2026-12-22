import init, { Engine } from "zenith-web";

import { DEMO_MOUNTS, nextFrame } from "./shared";

const WIDTH = 1280;
const HEIGHT = 720;
const SETTLE_QUIET_FRAMES = 20;
const SETTLE_LIMIT_FRAMES = 3600;
const PROBE_PATCHES = 8;
const PROBE_COLUMNS = 5;
const PROBE_ROWS = 3;
const PROBE_SCALE = 8;
const PROBE_GAP = 8;
const PROBE_ALPHAS = [0, 1, 127, 128, 254, 255];
const COLOR_PATCH_SOURCE = 2;
const STAT_NAMES = [
  "resident",
  "pages",
  "loading",
  "loaded",
  "evicted",
  "cancelled",
  "residentMb",
  "gpuMb",
  "budgetMb",
  "baseTiles",
  "baseTotal",
  "texelsPerPixel",
  "wanted",
  "started",
] as const;

type AtlasStats = Record<(typeof STAT_NAMES)[number], number>;
type Leg = { lon: number; lat: number; zoom: number; seconds: number };
type Settle = { frames: number; ms: number; loaded: number; tilesPerSecond: number | null };
type Flight = {
  legs: Leg[];
  frames: number;
  seconds: number;
  loaded: number;
  tilesPerSecond: number;
  worstIntervalMs: number;
  intervalP99Ms: number;
  worstFrameCallMs: number;
  frameCallP99Ms: number;
  peakResidentMb: number;
  peakGpuMb: number;
  budgetMb: number;
  overBudgetFrames: number;
};
type Timing = { mean: number; p50: number; p95: number; max: number };
type CodecBench = {
  tiles: number;
  bytesPerTile: number;
  decodeMs: Timing;
  copyCallMs: Timing;
  gpuDoneMs: Timing;
  parallelMsPerTile: number;
};
type PageBench = {
  codec: string;
  pages: number;
  bytesPerPage: number;
  baselineFrameMs: Timing;
  decodeFrameMs: Timing;
  decodeFrameWithGpuMs: Timing;
  mainThreadMsPerPage: number;
};
type ProbeCheck = { ready: number; mismatches: string[]; checked: number };
type Report = {
  name: string;
  userAgent: string;
  commands: string;
  canvas: [number, number];
  settles: Record<string, Settle>;
  flight: Flight | null;
  probe: ProbeCheck | null;
  webp: CodecBench | null;
  ktx2: PageBench | null;
  atlas: AtlasStats | null;
  engine: Record<string, unknown> | null;
  errors: string[];
  error: string | null;
};

const params = new URLSearchParams(location.search);
const canvas = element("zenith", HTMLCanvasElement);
const status = element("status", HTMLPreElement);

function element<T extends HTMLElement>(id: string, kind: new () => T): T {
  const found = document.getElementById(id);
  if (!(found instanceof kind)) {
    throw new Error(`#${id} is missing`);
  }
  return found;
}

function message(error: unknown): string {
  return error instanceof Error ? `${error.name}: ${error.message}` : String(error);
}

function parseCommands(text: string): [string, Float32Array][] {
  return text
    .split(";")
    .map((part) => part.trim())
    .filter((part) => part.length > 0)
    .map((part): [string, Float32Array] => {
      const [name = "", values = ""] = part.split(":");
      return [name, Float32Array.from(values.split(",").filter((value) => value.length > 0).map(Number))];
    });
}

function parseLegs(text: string): Leg[] {
  return text
    .split(";")
    .filter((part) => part.length > 0)
    .map((part) => {
      const [lon, lat, zoom, seconds] = part.split(",").map(Number);
      if (lon === undefined || lat === undefined || zoom === undefined || seconds === undefined) {
        throw new Error(`a fly leg needs lon,lat,zoom,seconds, got ${part}`);
      }
      return { lon, lat, zoom, seconds };
    });
}

function readAtlas(engine: Engine): AtlasStats {
  const values = new Float32Array(STAT_NAMES.length);
  const written = engine.query("stats", values);
  if (written !== STAT_NAMES.length) {
    throw new Error(`the atlas answered ${written} stats, expected ${STAT_NAMES.length}`);
  }
  const stats: Partial<AtlasStats> = {};
  STAT_NAMES.forEach((name, index) => {
    stats[name] = values[index] ?? Number.NaN;
  });
  if (!hasEveryStat(stats)) {
    throw new Error(`the atlas stats are incomplete: ${JSON.stringify(stats)}`);
  }
  return stats;
}

function hasEveryStat(stats: Partial<AtlasStats>): stats is AtlasStats {
  return STAT_NAMES.every((name) => stats[name] !== undefined);
}

function readEngine(engine: Engine): Record<string, unknown> {
  const stats = engine.stats();
  try {
    return {
      adapter: stats.adapter,
      width: stats.width,
      height: stats.height,
      intervalP99: stats.interval_p99,
      cpuP95: stats.cpu_p95,
      gpuTiming: stats.gpu_timing,
      gpuP95: stats.gpu_p95,
      passes: stats.pass_names.map((name, index) => ({ name, p95: stats.pass_p95[index] ?? Number.NaN })),
      memoryBytes: stats.memory_bytes,
    };
  } finally {
    stats.free();
  }
}

function percentile(values: number[], share: number): number {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.floor(share * sorted.length))] ?? Number.NaN;
}

async function settle(engine: Engine, until: (stats: AtlasStats) => boolean): Promise<Settle> {
  const start = performance.now();
  const loadedBefore = readAtlas(engine).loaded;
  let quiet = 0;
  let lastStarted = -1;
  for (let frame = 1; frame <= SETTLE_LIMIT_FRAMES; frame += 1) {
    engine.frame(await nextFrame());
    const stats = readAtlas(engine);
    const idle = stats.loading === 0 && stats.started === lastStarted && until(stats);
    lastStarted = stats.started;
    quiet = idle ? quiet + 1 : 0;
    if (quiet >= SETTLE_QUIET_FRAMES) {
      const ms = performance.now() - start;
      const loaded = stats.loaded - loadedBefore;
      return { frames: frame, ms, loaded, tilesPerSecond: loaded > 0 ? loaded / ((ms - quiet * 16.7) / 1000) : null };
    }
  }
  throw new Error(`the atlas did not settle in ${SETTLE_LIMIT_FRAMES} frames: ${JSON.stringify(readAtlas(engine))}`);
}

function baseComplete(stats: AtlasStats): boolean {
  return stats.baseTiles === stats.baseTotal;
}

async function fly(engine: Engine, legs: Leg[]): Promise<Flight> {
  const intervals: number[] = [];
  const calls: number[] = [];
  const before = readAtlas(engine);
  let peakResidentMb = 0;
  let peakGpuMb = 0;
  let overBudgetFrames = 0;
  let previous = await nextFrame();
  const start = previous;
  for (const leg of legs) {
    engine.command("fly", Float32Array.of(leg.lon, leg.lat, leg.zoom, leg.seconds));
    const frames = Math.ceil(leg.seconds * 60) + 30;
    for (let frame = 0; frame < frames; frame += 1) {
      const now = await nextFrame();
      intervals.push(now - previous);
      previous = now;
      const callStart = performance.now();
      engine.frame(now);
      calls.push(performance.now() - callStart);
      const stats = readAtlas(engine);
      peakResidentMb = Math.max(peakResidentMb, stats.residentMb);
      peakGpuMb = Math.max(peakGpuMb, stats.gpuMb);
      if (stats.gpuMb > stats.budgetMb || stats.resident > stats.pages) {
        overBudgetFrames += 1;
      }
    }
  }
  const after = readAtlas(engine);
  const seconds = (previous - start) / 1000;
  return {
    legs,
    frames: intervals.length,
    seconds,
    loaded: after.loaded - before.loaded,
    tilesPerSecond: (after.loaded - before.loaded) / seconds,
    worstIntervalMs: Math.max(...intervals),
    intervalP99Ms: percentile(intervals, 0.99),
    worstFrameCallMs: Math.max(...calls),
    frameCallP99Ms: percentile(calls, 0.99),
    peakResidentMb,
    peakGpuMb,
    budgetMb: after.budgetMb,
    overBudgetFrames,
  };
}

function snapshot(): Promise<Blob> {
  return new Promise((resolve, reject) => {
    canvas.toBlob((blob) => {
      if (blob === null) {
        reject(new Error("canvas.toBlob produced no image"));
      } else {
        resolve(blob);
      }
    }, "image/png");
  });
}

async function pixels(blob: Blob): Promise<ImageData> {
  const bitmap = await createImageBitmap(blob, { colorSpaceConversion: "none", premultiplyAlpha: "none" });
  const surface = new OffscreenCanvas(bitmap.width, bitmap.height);
  const context = surface.getContext("2d", { willReadFrequently: true });
  if (context === null) {
    throw new Error("no 2d context for the probe readback");
  }
  context.drawImage(bitmap, 0, 0);
  bitmap.close();
  return context.getImageData(0, 0, surface.width, surface.height);
}

function probeTexel(index: number): [number, number, number, number] {
  const value = index * 17;
  return [value % 256, 255 - (value % 256), (value * 7) % 256, PROBE_ALPHAS[index % PROBE_ALPHAS.length] ?? 0];
}

function checkProbe(image: ImageData, ready: number): ProbeCheck {
  const mismatches: string[] = [];
  let checked = 0;
  for (let patch = 0; patch < PROBE_PATCHES; patch += 1) {
    for (let texel = 0; texel < PROBE_COLUMNS * PROBE_ROWS; texel += 1) {
      const x = PROBE_GAP + patch * (PROBE_COLUMNS * PROBE_SCALE + PROBE_GAP) + (texel % PROBE_COLUMNS) * PROBE_SCALE + 4;
      const y = PROBE_GAP + Math.floor(texel / PROBE_COLUMNS) * PROBE_SCALE + 4;
      const [r, g, b, a] = probeTexel(texel);
      const shown = patch % 2 === 1 ? [a, a, a] : [r, g, b];
      const tolerance = Math.floor(patch / 2) === COLOR_PATCH_SOURCE ? 1 : 0;
      const offset = (y * image.width + x) * 4;
      const actual = [image.data[offset], image.data[offset + 1], image.data[offset + 2]];
      checked += 1;
      if (shown.some((value, channel) => Math.abs((actual[channel] ?? -999) - value) > tolerance)) {
        mismatches.push(`patch ${patch} texel ${texel}: ${actual.join(",")} against ${shown.join(",")}`);
      }
    }
  }
  return { ready, mismatches, checked };
}

const BENCH_REGION = { level: 86400, row: 10, col: 48, rows: 4, cols: 4 };
const BENCH_ROUNDS = 4;
const USAGE_COPY_DST = 0x02;
const USAGE_TEXTURE_BINDING = 0x04;
const USAGE_RENDER_ATTACHMENT = 0x10;
const CODEC_NAMES = ["bc7", "astc", "etc2"];

function timing(values: number[]): Timing {
  const mean = values.reduce((sum, value) => sum + value, 0) / Math.max(values.length, 1);
  return { mean, p50: percentile(values, 0.5), p95: percentile(values, 0.95), max: Math.max(...values) };
}

function benchTiles(): string[] {
  const paths: string[] = [];
  for (let row = BENCH_REGION.row; row < BENCH_REGION.row + BENCH_REGION.rows; row += 1) {
    for (let col = BENCH_REGION.col; col < BENCH_REGION.col + BENCH_REGION.cols; col += 1) {
      paths.push(`/assets/cache/earth-tiles/${BENCH_REGION.level}/${row}-${col}.webp`);
    }
  }
  return paths;
}

async function benchWebp(): Promise<CodecBench> {
  const adapter = await navigator.gpu.requestAdapter();
  if (adapter === null) {
    throw new Error("no WebGPU adapter for the WebP bench");
  }
  const device = await adapter.requestDevice();
  const texture = device.createTexture({
    size: [908, 908],
    format: "rgba8unorm-srgb",
    usage: USAGE_COPY_DST | USAGE_TEXTURE_BINDING | USAGE_RENDER_ATTACHMENT,
  });
  const blobs = await Promise.all(benchTiles().map(async (path) => (await fetch(path)).blob()));
  const options: ImageBitmapOptions = { colorSpaceConversion: "none", premultiplyAlpha: "none" };
  const decode: number[] = [];
  const copy: number[] = [];
  const gpu: number[] = [];
  for (let round = 0; round < BENCH_ROUNDS; round += 1) {
    for (const blob of blobs) {
      const start = performance.now();
      const bitmap = await createImageBitmap(blob, options);
      const decoded = performance.now();
      device.queue.copyExternalImageToTexture({ source: bitmap }, { texture, origin: [4, 4, 0] }, [900, 900]);
      const copied = performance.now();
      bitmap.close();
      await device.queue.onSubmittedWorkDone();
      decode.push(decoded - start);
      copy.push(copied - decoded);
      gpu.push(performance.now() - copied);
    }
  }
  const parallelStart = performance.now();
  const bitmaps = await Promise.all(blobs.map((blob) => createImageBitmap(blob, options)));
  for (const bitmap of bitmaps) {
    device.queue.copyExternalImageToTexture({ source: bitmap }, { texture, origin: [4, 4, 0] }, [900, 900]);
    bitmap.close();
  }
  await device.queue.onSubmittedWorkDone();
  const parallelMsPerTile = (performance.now() - parallelStart) / blobs.length;
  texture.destroy();
  device.destroy();
  return {
    tiles: blobs.length,
    bytesPerTile: blobs.reduce((sum, blob) => sum + blob.size, 0) / blobs.length,
    decodeMs: timing(decode),
    copyCallMs: timing(copy),
    gpuDoneMs: timing(gpu),
    parallelMsPerTile,
  };
}

async function benchKtx2(engine: Engine): Promise<PageBench> {
  const report = new Float32Array(5);
  engine.command(
    "ktx2",
    Float32Array.of(BENCH_REGION.level, BENCH_REGION.row, BENCH_REGION.col, BENCH_REGION.rows, BENCH_REGION.cols, BENCH_ROUNDS),
  );
  const baseline: number[] = [];
  const decode: number[] = [];
  const decodeWithGpu: number[] = [];
  for (let frame = 0; frame < SETTLE_LIMIT_FRAMES; frame += 1) {
    const now = await nextFrame();
    engine.query("ktx2", report);
    const before = report[2] ?? 0;
    const start = performance.now();
    engine.frame(now);
    const called = performance.now();
    await engine.work_done();
    const finished = performance.now();
    engine.query("ktx2", report);
    if ((report[2] ?? 0) > before) {
      decode.push(called - start);
      decodeWithGpu.push(finished - start);
    } else {
      baseline.push(called - start);
    }
    if ((report[3] ?? 0) > 0 && report[2] === report[3]) {
      const base = percentile(baseline, 0.5);
      return {
        codec: CODEC_NAMES[report[0] ?? -1] ?? "none",
        pages: report[2] ?? 0,
        bytesPerPage: (report[4] ?? 0) / (BENCH_REGION.rows * BENCH_REGION.cols),
        baselineFrameMs: timing(baseline),
        decodeFrameMs: timing(decode),
        decodeFrameWithGpuMs: timing(decodeWithGpu),
        mainThreadMsPerPage: timing(decode).mean - base,
      };
    }
  }
  throw new Error(`the KTX2 bench did not finish: ${Array.from(report).join(",")}`);
}

async function post(path: string, body: Blob | string, type: string): Promise<void> {
  const response = await fetch(path, { method: "POST", headers: { "content-type": type }, body });
  if (!response.ok) {
    throw new Error(`POST ${path} answered ${response.status}: ${await response.text()}`);
  }
}

async function run(): Promise<void> {
  const name = params.get("name") ?? "atlas-harness";
  const report: Report = {
    name,
    userAgent: navigator.userAgent,
    commands: params.get("cmd") ?? "",
    canvas: [0, 0],
    settles: {},
    flight: null,
    probe: null,
    webp: null,
    ktx2: null,
    atlas: null,
    engine: null,
    errors: [],
    error: null,
  };
  try {
    await init();
    const engine = await Engine.create(canvas, { scene: "atlas", mounts: DEMO_MOUNTS });
    engine.set_error_callback((text: string) => {
      report.errors.push(text);
    });
    engine.set_fixed_size(WIDTH, HEIGHT);
    engine.set_quality("full");
    for (const [command, values] of parseCommands(report.commands)) {
      engine.command(command, values);
    }
    status.textContent = "settling";
    report.settles["start"] = await settle(engine, baseComplete);
    const legs = parseLegs(params.get("fly") ?? "");
    if (legs.length > 0) {
      status.textContent = "flying";
      report.flight = await fly(engine, legs);
      report.settles["arrival"] = await settle(engine, baseComplete);
    }
    if (params.get("bench") === "1") {
      status.textContent = "benchmarking";
      report.webp = await benchWebp();
      report.ktx2 = await benchKtx2(engine);
    }
    if (params.get("probe") === "1") {
      engine.command("probe", Float32Array.of(1));
      const ready = new Float32Array(1);
      report.settles["probe"] = await settle(engine, (stats) => {
        engine.query("probe", ready);
        return baseComplete(stats) && ready[0] === 4;
      });
      engine.frame(await nextFrame());
      const shot = await snapshot();
      report.probe = checkProbe(await pixels(shot), ready[0] ?? 0);
    }
    engine.frame(await nextFrame());
    const shot = await snapshot();
    report.canvas = [canvas.width, canvas.height];
    await post(`/shot?name=${encodeURIComponent(name)}`, shot, "image/png");
    report.atlas = readAtlas(engine);
    report.engine = readEngine(engine);
  } catch (error) {
    report.error = message(error);
  }
  status.textContent = report.error ?? "done";
  await post(`/report?name=${encodeURIComponent(name)}`, JSON.stringify(report, null, 2), "application/json");
}

await run();
