import init from "zenith-web";

import { Hud } from "./hud";
import {
  EntryRecorder,
  type EntrySummary,
  type HeapSample,
  type Headroom,
  IntervalRecorder,
  type IntervalSummary,
  calibrateRefresh,
  headroom,
  heap,
  summarize,
} from "./measure";
import { ReelPlayer, type ReelLog, parseSteps } from "./reel";
import { Session, parsePower } from "./session";
import {
  type AdapterReport,
  type StatsReport,
  adapterLabel,
  browserAdapter,
  drawnAlone,
  isRecord,
  leaveIfAsked,
  message,
  nextFrame,
  parseSize,
  post,
  readStats,
  requireElement,
} from "./shared";

const WARMUP_MS = 1000;
const CALIBRATION_FRAMES = 60;
const NOTES = [
  "gpu ms are timestamp-query spans per pass (Metal samples start of vertex to end of fragment), charged from the previous pass's end; they measure busy time at the GPU's current clock",
  "at one frame per refresh Apple GPUs clock down, so gpu ms at load 1 overstate cost by about 2.5x; headroom steps at load 2 and above show the cost near full clock",
  "Chrome quantizes timestamps to 65.536 us unless started with --enable-webgpu-developer-features; per-pass means stay usable, p50 of small passes does not",
  "cpu ms is engine time per refresh callback (all frames of a load step), from performance.now; cpuP50 / load is per frame",
  "headroom capacity is the largest frames-per-refresh load whose refresh-interval p95 stays within 10% of load 1 and whose GPU backlog stays under two refreshes",
];

type SceneResult = {
  scene: string;
  seconds: number;
  switchMs: number;
  firstFrameMs: number;
  frames: IntervalSummary;
  engine: StatsReport;
  headroom: Headroom | null;
  longTasks: EntrySummary;
  longAnimationFrames: EntrySummary;
  heapBefore: HeapSample | null;
  heapAfter: HeapSample | null;
  sequence: ReelLog[];
};

type BenchReport = {
  name: string;
  url: string;
  userAgent: string;
  startedAt: string;
  browserAdapter: AdapterReport | null;
  adapter: string;
  features: string[];
  powerPreference: string;
  devicePixelRatio: number;
  viewport: { width: number; height: number };
  screen: { width: number; height: number };
  requestedSize: [number, number] | null;
  refreshMs: number;
  crossOriginIsolated: boolean;
  notes: string[];
  load: {
    wasmFetchedMs: number | null;
    wasmCompiledMs: number;
    engineCreatedMs: number;
    firstFrameMs: number;
  };
  scenes: SceneResult[];
  error: string | null;
};

type Plan = {
  scenes: string[];
  seconds: number;
  size: [number, number] | null;
  headroom: boolean;
  name: string;
};

const canvas = requireElement("zenith", HTMLCanvasElement);
const hudCanvas = requireElement("hud-canvas", HTMLCanvasElement);
const sheet = requireElement("sheet", HTMLElement);
const status = requireElement("status", HTMLParagraphElement);
const setup = requireElement("setup", HTMLFormElement);
const sceneList = requireElement("scene-list", HTMLFieldSetElement);
const secondsInput = requireElement("seconds", HTMLInputElement);
const sizeInput = requireElement("size", HTMLInputElement);
const headroomInput = requireElement("headroom", HTMLInputElement);
const runButton = requireElement("run", HTMLButtonElement);
const results = requireElement("results", HTMLElement);
const summaryBody = requireElement("summary", HTMLTableElement).tBodies[0];
const passesBody = requireElement("passes", HTMLTableElement).tBodies[0];
const facts = requireElement("facts", HTMLDListElement);
const params = new URLSearchParams(location.search);

function say(text: string): void {
  status.textContent = text;
}

function browserName(): string {
  const agent = navigator.userAgent;
  if (/Edg\//.test(agent)) {
    return "edge";
  }
  if (/Chrome\//.test(agent)) {
    return /HeadlessChrome/.test(agent) ? "chrome-headless" : "chrome";
  }
  if (/Firefox\//.test(agent)) {
    return "firefox";
  }
  return /Safari\//.test(agent) ? "safari" : "browser";
}

function number(name: string, fallback: number): number {
  const text = params.get(name);
  if (text === null) {
    return fallback;
  }
  const value = Number(text);
  if (!Number.isFinite(value) || value <= 0) {
    throw new Error(`${name} must be a positive number, got ${text}`);
  }
  return value;
}

async function loadSequences(): Promise<Record<string, unknown>> {
  const response = await fetch("sequences.json");
  if (!response.ok) {
    throw new Error(`sequences.json answered ${response.status}`);
  }
  const all: unknown = await response.json();
  if (!isRecord(all)) {
    throw new Error("sequences.json must map scene names to step arrays");
  }
  return all;
}

function wasmFetched(): number | null {
  const entry = performance
    .getEntriesByType("resource")
    .find((resource) => resource.name.endsWith("zenith_bg.wasm"));
  return entry instanceof PerformanceResourceTiming ? entry.responseEnd : null;
}

function cell(row: HTMLTableRowElement, text: string): void {
  const td = document.createElement("td");
  td.textContent = text;
  row.append(td);
}

function ms(value: number, digits = 2): string {
  return Number.isFinite(value) ? value.toFixed(digits) : "–";
}

function show(report: BenchReport): void {
  results.hidden = false;
  summaryBody?.replaceChildren();
  passesBody?.replaceChildren();
  for (const result of report.scenes) {
    const row = document.createElement("tr");
    const engine = result.engine;
    cell(row, result.scene);
    cell(row, `${engine.width}×${engine.height} ${engine.quality} @${ms(engine.renderScale)}`);
    cell(row, `${ms(result.frames.p50)} / ${ms(result.frames.p95)} / ${ms(result.frames.p99)}`);
    cell(row, `${result.frames.dropped} of ${result.frames.count}`);
    cell(row, `${ms(engine.cpuP50 / engine.load, 3)} ms`);
    cell(row, engine.gpuTiming ? `${ms(engine.gpuP50)} ms` : "no timestamps");
    const room = result.headroom;
    cell(row, room === null ? "skipped" : `×${room.capacity} (${ms(room.msPerFrameAtCapacity)} ms/frame)`);
    cell(row, room === null ? "–" : `${ms(room.gpuP50AtCapacity)} ms`);
    cell(row, `${ms(engine.memoryBytes / 1048576, 1)} MiB`);
    const loaf = result.longAnimationFrames;
    cell(row, loaf.supported ? `${loaf.count} (${ms(loaf.blockingMs, 0)} ms blocking)` : "n/a");
    summaryBody?.append(row);
    const capacity = room?.steps.find((step) => step.load === room.capacity);
    for (const pass of engine.passes) {
      const passRow = document.createElement("tr");
      cell(passRow, result.scene);
      cell(passRow, pass.name);
      cell(passRow, `${ms(pass.ms, 3)} ms`);
      cell(passRow, `${ms(pass.p50, 3)} / ${ms(pass.p95, 3)} ms`);
      const loaded = capacity?.passes.find((entry) => entry.name === pass.name);
      cell(passRow, loaded === undefined ? "–" : `${ms(loaded.ms, 3)} ms`);
      passesBody?.append(passRow);
    }
  }
  const entries: [string, string][] = [
    ["browser", report.userAgent],
    ["adapter", `${report.adapter}${report.browserAdapter === null ? "" : ` (${adapterLabel(report.browserAdapter)})`}`],
    ["features", report.features.join(", ")],
    ["display", `refresh ${ms(report.refreshMs)} ms · dpr ${report.devicePixelRatio} · viewport ${report.viewport.width}×${report.viewport.height}`],
    [
      "load",
      `wasm fetched ${ms(report.load.wasmFetchedMs ?? Number.NaN, 0)} · compiled ${ms(report.load.wasmCompiledMs, 0)} · engine ${ms(report.load.engineCreatedMs, 0)} · first frame ${ms(report.load.firstFrameMs, 0)} ms`,
    ],
  ];
  facts.replaceChildren(
    ...entries.flatMap(([term, detail]) => {
      const dt = document.createElement("dt");
      dt.textContent = term;
      const dd = document.createElement("dd");
      dd.textContent = detail;
      return [dt, dd];
    }),
  );
}

async function measureScene(
  session: Session,
  hud: Hud,
  scene: string,
  plan: Plan,
  sequences: Record<string, unknown>,
  refreshMs: number,
): Promise<SceneResult> {
  say(`${scene}: switching`);
  const switchStarted = performance.now();
  session.setScene(scene);
  const switchMs = performance.now() - switchStarted;
  const drawn = readStats(session.engine).frames;
  while (readStats(session.engine).frames === drawn) {
    await session.clock.next();
  }
  const firstFrameMs = performance.now() - switchStarted;
  say(`${scene}: warming up`);
  await session.clock.after(WARMUP_MS);
  const steps = sequences[scene] === undefined ? [] : parseSteps(sequences[scene], `sequences.json ${scene}`);
  const player = new ReelPlayer({ name: scene, size: null, seconds: 0, steps }, session, canvas, hud);
  const detach = session.clock.on((now) => player.advance(now));
  const heapBefore = heap();
  const longTasks = new EntryRecorder("longtask");
  const longFrames = new EntryRecorder("long-animation-frame");
  session.engine.reset_stats();
  const intervals = new IntervalRecorder(session);
  say(`${scene}: measuring ${plan.seconds} s`);
  await session.clock.after(plan.seconds * 1000);
  const frames = summarize(intervals.finish(), refreshMs);
  const engine = readStats(session.engine);
  const longTaskSummary = longTasks.finish();
  const longFrameSummary = longFrames.finish();
  const heapAfter = heap();
  detach();
  const room = plan.headroom
    ? await headroom(
        session,
        refreshMs,
        {
          settleMs: number("settle", 500),
          windowMs: number("window", 1500),
          maxLoad: number("maxload", 128),
          degrade: number("degrade", 0.1),
        },
        (text) => say(`${scene}: ${text}`),
      )
    : null;
  return {
    scene,
    seconds: plan.seconds,
    switchMs,
    firstFrameMs,
    frames,
    engine,
    headroom: room,
    longTasks: longTaskSummary,
    longAnimationFrames: longFrameSummary,
    heapBefore,
    heapAfter,
    sequence: player.log,
  };
}

async function run(session: Session, hud: Hud, plan: Plan, partial: Omit<BenchReport, "scenes" | "error">): Promise<BenchReport> {
  const report: BenchReport = { ...partial, scenes: [], error: null };
  sheet.classList.add("running");
  session.engine.start();
  try {
    const sequences = await loadSequences();
    for (const scene of plan.scenes) {
      report.scenes.push(await measureScene(session, hud, scene, plan, sequences, report.refreshMs));
    }
    say(`done: ${plan.scenes.length} scene(s)`);
  } catch (error) {
    report.error = message(error);
    say(`failed: ${report.error}`);
    status.classList.add("failed");
  }
  session.engine.stop();
  sheet.classList.remove("running");
  show(report);
  if (params.get("auto") === "1") {
    await post(`/report?name=${encodeURIComponent(plan.name)}`, JSON.stringify(report, null, 2), "application/json");
    say(`${status.textContent ?? ""}\nreport saved as reports/${plan.name}.json`);
  }
  leaveIfAsked();
  return report;
}

function planFromPage(scenes: string[]): Plan {
  const chosen = [...sceneList.querySelectorAll("input")].filter((input) => input.checked).map((input) => input.value);
  return {
    scenes: chosen.length > 0 ? chosen : scenes,
    seconds: Number(secondsInput.value) || 10,
    size: parseSize(sizeInput.value.length > 0 ? sizeInput.value : null),
    headroom: headroomInput.checked,
    name: params.get("name") ?? `bench-${browserName()}`,
  };
}

async function main(): Promise<void> {
  say("loading and calibrating the display refresh");
  const requested = params.get("scenes")?.split(",").filter((scene) => scene.length > 0) ?? null;
  const first = requested?.[0] ?? "pool";
  const loading = (async () => {
    await init();
    const wasmCompiledMs = performance.now();
    const session = await Session.open(canvas, first, parsePower(params.get("power")));
    const engineCreatedMs = performance.now();
    while (readStats(session.engine).frames === 0) {
      session.engine.frame(await nextFrame());
    }
    await session.engine.work_done();
    return { session, wasmCompiledMs, engineCreatedMs, firstFrameMs: performance.now() };
  })();
  const refreshMs = await calibrateRefresh(CALIBRATION_FRAMES);
  const { session, wasmCompiledMs, engineCreatedMs, firstFrameMs } = await loading;
  const size = parseSize(params.get("size"));
  session.settings.fixedSize = size;
  session.settings.quality = params.get("quality") ?? "full";
  session.settings.load = number("load", 1);
  session.apply();
  const hud = new Hud(hudCanvas);
  const drawHud = params.get("hud") === "1";
  hud.mode = drawHud ? "full" : "off";
  hud.legendVisible = false;
  let previous: number | null = null;
  session.onFrame = drawHud
    ? (now) => {
        if (previous !== null) {
          hud.sample(now - previous);
        }
        if (previous === null || Math.floor(now / 250) !== Math.floor(previous / 250)) {
          hud.setStats(readStats(session.engine), "");
        }
        previous = now;
        hud.draw();
      }
    : null;
  session.onFailure = (text) => {
    say(`engine stopped: ${text}`);
    status.classList.add("failed");
  };
  session.engine.start();
  await session.clock.next();
  const scenes = drawnAlone(session.engine.scenes);
  const adapter = await browserAdapter();
  const stats = readStats(session.engine);
  const partial: Omit<BenchReport, "scenes" | "error"> = {
    name: params.get("name") ?? `bench-${browserName()}`,
    url: location.href,
    userAgent: navigator.userAgent,
    startedAt: new Date().toISOString(),
    browserAdapter: adapter,
    adapter: stats.adapter,
    features: stats.features,
    powerPreference: session.engine.power_preference,
    devicePixelRatio: window.devicePixelRatio,
    viewport: { width: window.innerWidth, height: window.innerHeight },
    screen: { width: screen.width, height: screen.height },
    requestedSize: size,
    refreshMs,
    crossOriginIsolated: window.crossOriginIsolated,
    notes: NOTES,
    load: { wasmFetchedMs: wasmFetched(), wasmCompiledMs, engineCreatedMs, firstFrameMs },
  };
  sceneList.append(
    ...scenes.map((scene) => {
      const label = document.createElement("label");
      const box = document.createElement("input");
      box.type = "checkbox";
      box.value = scene;
      box.checked = requested === null || requested.includes(scene);
      label.append(box, scene);
      return label;
    }),
  );
  secondsInput.value = String(number("seconds", 10));
  sizeInput.value = size === null ? "" : `${size[0]}x${size[1]}`;
  headroomInput.checked = params.get("headroom") !== "0";
  say(`ready · ${scenes.length} scene(s) · refresh ${refreshMs.toFixed(2)} ms`);
  setup.addEventListener("submit", (event) => {
    event.preventDefault();
    runButton.disabled = true;
    const plan = planFromPage(scenes);
    session.settings.fixedSize = plan.size;
    session.apply();
    void run(session, hud, plan, { ...partial, name: plan.name, requestedSize: plan.size }).finally(() => {
      runButton.disabled = false;
    });
  });
  if (params.get("auto") === "1") {
    const missing = requested?.filter((scene) => !scenes.includes(scene)) ?? [];
    if (missing.length > 0) {
      throw new Error(`scenes ${missing.join(", ")} are not in this build (${scenes.join(", ")})`);
    }
    runButton.disabled = true;
    await run(session, hud, planFromPage(scenes), partial);
  }
}

main().catch(async (error: unknown) => {
  const text = message(error);
  say(`benchmark failed: ${text}`);
  status.classList.add("failed");
  if (params.get("auto") === "1") {
    const name = params.get("name") ?? `bench-${browserName()}`;
    await post(`/report?name=${encodeURIComponent(name)}`, JSON.stringify({ name, userAgent: navigator.userAgent, error: text }), "application/json");
    leaveIfAsked();
  }
});
