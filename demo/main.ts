import init, { Engine } from "zenith-web";

import { HUD_MODES, Hud } from "./hud";
import { Recorder, type RecordingResult } from "./record";
import { ReelPlayer, loadReel, type ReelLog } from "./reel";
import { Session, parsePower } from "./session";
import {
  type AdapterReport,
  DEMO_MOUNTS,
  type StatsReport,
  adapterLabel,
  browserAdapter,
  browserLabel,
  leaveIfAsked,
  message,
  parseCommands,
  parseSize,
  post,
  readStats,
  requireElement,
} from "./shared";

const CAPTURE_WIDTH = 1280;
const CAPTURE_HEIGHT = 720;
const CAPTURE_STEP_MS = 1000 / 60;
const LIVE_MEASURE_MS = 2500;
const PROBE_TIMEOUT_MS = 5000;
const READY_TIMEOUT_MS = 30000;
const STATS_INTERVAL_MS = 250;
const DEFAULT_BITRATE_MBPS = 40;
const LEVELS = ["full", "high", "medium", "low", "minimum"];
const LEGEND = ["drag  orbit", "wheel · pinch  zoom", "1–9  scenes", "H  hud   A  auto quality   [ ]  level", "R  record"];

type CaptureReport = {
  name: string;
  scene: string;
  frames: number;
  userAgent: string;
  navigatorGpu: boolean;
  browserAdapter: AdapterReport | null;
  timings: {
    wasmReadyMs: number | null;
    engineReadyMs: number | null;
    firstFrameMs: number | null;
    captureMs: number | null;
  };
  shot: string | null;
  stats: StatsReport | null;
  probe: string | null;
  errors: string[];
  error: string | null;
};

type ReelReport = {
  name: string;
  reel: string;
  userAgent: string;
  browserAdapter: AdapterReport | null;
  recording: RecordingResult | null;
  log: ReelLog[];
  stats: StatsReport | null;
  recreations: number;
  error: string | null;
};

const canvas = requireElement("zenith", HTMLCanvasElement);
const hudCanvas = requireElement("hud-canvas", HTMLCanvasElement);
const status = requireElement("hud", HTMLPreElement);
const rec = requireElement("rec", HTMLDivElement);
const controls = requireElement("controls", HTMLElement);
const sceneButtons = requireElement("scenes", HTMLDivElement);
const qualitySelect = requireElement("quality", HTMLSelectElement);
const hudToggle = requireElement("toggle-hud", HTMLButtonElement);
const recordToggle = requireElement("toggle-record", HTMLButtonElement);
const params = new URLSearchParams(location.search);

function fail(text: string): void {
  status.textContent = text;
  status.classList.add("failed");
}

function formatStatus(stats: StatsReport, adapter: string): string {
  const gpu = stats.gpuTiming
    ? `${stats.gpuMs.toFixed(2)} ms  ${stats.passes.map((pass) => `${pass.name} ${pass.ms.toFixed(2)}`).join("  ")}`
    : "no timestamp queries";
  return [
    `${stats.scene}  ${stats.width}x${stats.height}  ${stats.quality} scale ${stats.renderScale.toFixed(2)}`,
    `fps ${stats.fps.toFixed(1)}  frame p95 ${stats.intervalP95.toFixed(2)} ms`,
    `cpu ${stats.cpuMs.toFixed(2)} ms  gpu busy ${gpu}`,
    `draws ${stats.drawCalls}  memory ${(stats.memoryBytes / 1048576).toFixed(1)} MiB`,
    adapter.length > 0 ? `${stats.adapter} (${adapter})` : stats.adapter,
  ].join("\n");
}

function applyCommands(engine: Engine): void {
  for (const [name, values] of parseCommands(params.get("cmd") ?? "")) {
    engine.command(name, values);
  }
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

function sleep(ms: number): Promise<void> {
  return new Promise((done) => setTimeout(done, ms));
}

async function capture(scene: string, frames: number, name: string): Promise<void> {
  const report: CaptureReport = {
    name,
    scene,
    frames,
    userAgent: navigator.userAgent,
    navigatorGpu: "gpu" in navigator,
    browserAdapter: null,
    timings: { wasmReadyMs: null, engineReadyMs: null, firstFrameMs: null, captureMs: null },
    shot: null,
    stats: null,
    probe: null,
    errors: [],
    error: null,
  };
  status.textContent = `capturing ${scene} for ${frames} frames`;
  try {
    await init();
    report.timings.wasmReadyMs = performance.now();
    const engine = await Engine.create(canvas, { scene, mounts: DEMO_MOUNTS });
    report.timings.engineReadyMs = performance.now();
    engine.set_error_callback((text: string) => {
      report.errors.push(text);
    });
    applyCommands(engine);
    engine.set_fixed_size(CAPTURE_WIDTH, CAPTURE_HEIGHT);
    report.browserAdapter = await browserAdapter();
    engine.set_quality("full");
    const readyDeadline = performance.now() + READY_TIMEOUT_MS;
    engine.frame(0);
    while (!engine.ready) {
      if (performance.now() > readyDeadline) {
        throw new Error(`scene ${scene} was not ready after ${READY_TIMEOUT_MS} ms`);
      }
      await sleep(50);
      engine.frame(0);
    }
    report.timings.firstFrameMs = performance.now();
    for (let index = 1; index <= frames; index += 1) {
      engine.frame(index * CAPTURE_STEP_MS);
    }
    const shot = await snapshot();
    report.timings.captureMs = performance.now();
    await post(`/shot?name=${encodeURIComponent(name)}`, shot, "image/png");
    report.shot = `reports/${name}.png`;

    const probe = engine.load_texture("/probe.png");
    engine.start();
    await sleep(LIVE_MEASURE_MS);
    const deadline = performance.now() + PROBE_TIMEOUT_MS;
    while (engine.texture_state(probe) === "pending" && performance.now() < deadline) {
      await sleep(50);
    }
    engine.stop();
    report.probe = engine.texture_state(probe);
    report.stats = readStats(engine);
    status.textContent = formatStatus(report.stats, adapterLabel(report.browserAdapter));
  } catch (error) {
    report.error = message(error);
    fail(`capture failed: ${report.error}`);
  }
  await post(`/report?name=${encodeURIComponent(name)}`, JSON.stringify(report, null, 2), "application/json");
}

class Demo {
  private readonly hud = new Hud(hudCanvas);
  private recorder: Recorder | null = null;
  private reel: ReelPlayer | null = null;
  private lastFrame: number | null = null;
  private lastStats = Number.NEGATIVE_INFINITY;
  private adapter = "";
  private stats: StatsReport | null = null;

  constructor(private readonly session: Session) {}

  async run(): Promise<void> {
    this.adapter = [browserLabel(), "WebGPU", adapterLabel(await browserAdapter())].filter((part) => part.length > 0).join(" · ");
    const session = this.session;
    session.onFrame = (now) => this.frame(now);
    session.onFailure = (text) => {
      fail(`engine stopped: ${text}`);
      this.hud.setStatus(`stopped: ${text}`);
      this.hud.draw();
      const reel = this.reel;
      if (reel !== null) {
        this.reel = null;
        void this.finishReel(reel, performance.now(), text);
      }
    };
    session.onRecreated = () => {
      this.hud.setStatus(`device lost and recreated (${session.recreations})`);
      applyCommands(session.engine);
    };
    status.textContent = "";
    this.hud.setLegend(LEGEND);
    const reelName = params.get("reel");
    if (reelName !== null) {
      await this.startReel(reelName);
    } else {
      this.showControls();
    }
    window.addEventListener("keydown", (event) => this.key(event));
    canvas.focus();
    session.engine.start();
  }

  private frame(now: number): void {
    if (this.lastFrame !== null) {
      this.hud.sample(now - this.lastFrame);
    }
    this.lastFrame = now;
    const reel = this.reel;
    if (reel !== null) {
      let failure: string | null = null;
      let done = false;
      try {
        done = reel.advance(now);
      } catch (error) {
        failure = `reel step failed: ${message(error)}`;
        fail(failure);
      }
      if (done || failure !== null) {
        this.reel = null;
        void this.finishReel(reel, now, failure);
      }
    }
    if (now - this.lastStats >= STATS_INTERVAL_MS) {
      this.lastStats = now;
      this.stats = readStats(this.session.engine);
      this.hud.setStats(this.stats, this.adapter);
      this.syncControls();
    }
    this.hud.draw();
    this.recorder?.capture();
  }

  private showControls(): void {
    controls.hidden = false;
    sceneButtons.replaceChildren(
      ...this.session.engine.scenes.map((scene, index) => {
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = scene;
        button.title = `${scene} (${index + 1})`;
        button.addEventListener("click", () => this.switchScene(scene));
        return button;
      }),
    );
    qualitySelect.addEventListener("change", () => this.setQuality(qualitySelect.value));
    hudToggle.addEventListener("click", () => this.toggleHud());
    recordToggle.addEventListener("click", () => void this.toggleRecording());
    this.syncControls();
  }

  private syncControls(): void {
    for (const button of sceneButtons.querySelectorAll("button")) {
      button.setAttribute("aria-current", String(button.textContent === this.session.scene));
    }
    const settings = this.session.settings;
    if (qualitySelect.value !== settings.quality) {
      qualitySelect.value = settings.quality;
    }
    hudToggle.setAttribute("aria-pressed", String(this.hud.mode !== "off"));
    recordToggle.setAttribute("aria-pressed", String(this.recorder !== null));
  }

  private switchScene(scene: string): void {
    try {
      this.session.setScene(scene);
      applyCommands(this.session.engine);
      const url = new URL(location.href);
      url.searchParams.set("scene", scene);
      history.replaceState(null, "", url);
      this.hud.setStatus(null);
    } catch (error) {
      this.hud.setStatus(`cannot switch to ${scene}: ${message(error)}`);
    }
    this.syncControls();
  }

  private setQuality(quality: string): void {
    this.session.settings.quality = quality;
    this.session.apply();
    this.syncControls();
  }

  private toggleHud(): void {
    this.hud.mode = HUD_MODES[(HUD_MODES.indexOf(this.hud.mode) + 1) % HUD_MODES.length] ?? "full";
    this.hud.legendVisible = this.hud.mode === "full";
    this.syncControls();
  }

  private key(event: KeyboardEvent): void {
    if (event.repeat || event.metaKey || event.ctrlKey || event.altKey) {
      return;
    }
    const scenes = this.session.engine.scenes;
    const index = Number.parseInt(event.key, 10) - 1;
    const next = scenes[index];
    const level = LEVELS.indexOf(readStats(this.session.engine).quality);
    if (next !== undefined) {
      this.switchScene(next);
    } else if (event.code === "KeyH") {
      this.toggleHud();
    } else if (event.code === "KeyA") {
      this.setQuality("auto");
    } else if (event.code === "BracketLeft") {
      this.setQuality(LEVELS[Math.min(LEVELS.length - 1, level + 1)] ?? "minimum");
    } else if (event.code === "BracketRight") {
      this.setQuality(LEVELS[Math.max(0, level - 1)] ?? "full");
    } else if (event.code === "KeyR") {
      void this.toggleRecording();
    }
  }

  private startRecording(): Recorder {
    const megabits = Number(params.get("bitrate") ?? DEFAULT_BITRATE_MBPS);
    const recorder = new Recorder(canvas, hudCanvas, megabits * 1e6);
    recorder.start(performance.now());
    this.recorder = recorder;
    rec.hidden = false;
    this.syncControls();
    return recorder;
  }

  private async stopRecording(name: string): Promise<RecordingResult | null> {
    const recorder = this.recorder;
    if (recorder === null) {
      return null;
    }
    this.recorder = null;
    rec.hidden = true;
    this.syncControls();
    return recorder.finish(name, performance.now());
  }

  private async toggleRecording(): Promise<void> {
    try {
      if (this.recorder === null) {
        this.startRecording();
      } else {
        const saved = await this.stopRecording(`demo-${new Date().toISOString().replace(/[:.]/g, "-")}`);
        this.hud.setStatus(saved === null ? null : `saved ${saved.saved}`);
      }
    } catch (error) {
      this.hud.setStatus(`recording failed: ${message(error)}`);
    }
  }

  private async startReel(name: string): Promise<void> {
    const reel = await loadReel(name);
    const session = this.session;
    if (reel.size !== null && params.get("window") !== "1") {
      session.settings.fixedSize = reel.size;
    }
    session.settings.quality = "full";
    session.apply();
    session.engine.frame(performance.now());
    this.hud.legendVisible = params.get("legend") === "1";
    this.reel = new ReelPlayer(reel, session, canvas, this.hud);
    if (params.get("record") === "1") {
      this.startRecording();
    }
  }

  private async finishReel(reel: ReelPlayer, now: number, failure: string | null = null): Promise<void> {
    const report: ReelReport = {
      name: params.get("name") ?? reel.reel.name,
      reel: reel.reel.name,
      userAgent: navigator.userAgent,
      browserAdapter: await browserAdapter(),
      recording: null,
      log: reel.log,
      stats: this.stats,
      recreations: this.session.recreations,
      error: failure,
    };
    try {
      report.recording = await this.stopRecording(report.name);
    } catch (error) {
      report.error = [failure, message(error)].filter((text) => text !== null).join("; ");
    }
    this.hud.setStatus(report.error ?? `reel ${reel.reel.name} finished at ${(now / 1000).toFixed(1)} s`);
    if (params.get("record") === "1" || params.has("name")) {
      await post(`/report?name=${encodeURIComponent(`${report.name}-reel`)}`, JSON.stringify(report, null, 2), "application/json");
      leaveIfAsked();
    }
  }
}

async function interactive(scene: string): Promise<void> {
  await init();
  const session = await Session.open(canvas, scene, parsePower(params.get("power")));
  applyCommands(session.engine);
  const size = parseSize(params.get("size"));
  if (size !== null) {
    session.settings.fixedSize = size;
    session.apply();
  }
  await new Demo(session).run();
}

async function main(): Promise<void> {
  const shot = params.get("shot");
  if (shot !== null) {
    const frames = Number.parseInt(params.get("frames") ?? "60", 10);
    await capture(shot, Number.isFinite(frames) && frames > 0 ? frames : 60, params.get("name") ?? shot);
  } else {
    await interactive(params.get("scene") ?? "lab");
  }
}

main().catch(async (error: unknown) => {
  const text = `zenith failed to start: ${message(error)}`;
  fail(text);
  const reel = params.get("reel");
  if (reel !== null && (params.get("record") === "1" || params.has("name"))) {
    const name = params.get("name") ?? reel;
    await post(`/report?name=${encodeURIComponent(`${name}-reel`)}`, JSON.stringify({ name, reel, userAgent: navigator.userAgent, error: text }, null, 2), "application/json");
    leaveIfAsked();
  }
});
