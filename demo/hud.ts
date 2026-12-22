import type { StatsReport } from "./shared";

const GRAPH_SAMPLES = 180;
const SANS = `-apple-system, BlinkMacSystemFont, "SF Pro Text", "Inter", "Segoe UI", system-ui, sans-serif`;
const MONO = `ui-monospace, "SF Mono", SFMono-Regular, Menlo, Consolas, monospace`;
const INK = "#eef1f6";
const DIM = "#8d96a8";
const FAINT = "rgba(238, 241, 246, 0.14)";
const PANEL = "rgba(7, 8, 12, 0.66)";
const BAR = "#a9c7ff";
const WARN = "#ffc46b";
const PASS_COLORS = ["#a9c7ff", "#8be0c9", "#f3b6ff", "#ffd59a", "#c2f08f", "#9fe7ff", "#ffb3a7", "#d5c7ff"];

export type Caption = { title: string; detail: string };

export const HUD_MODES = ["full", "compact", "off"] as const;

export type HudMode = (typeof HUD_MODES)[number];

function fixed(value: number, digits: number): string {
  return Number.isFinite(value) ? value.toFixed(digits) : "–";
}

export class Hud {
  readonly canvas: HTMLCanvasElement;
  private readonly context: CanvasRenderingContext2D;
  private intervals: number[] = [];
  private stats: StatsReport | null = null;
  private adapter = "";
  private status: string | null = null;
  private caption: Caption | null = null;
  private title: Caption | null = null;
  private veil = 0;
  private legend: string[] = [];
  mode: HudMode = "full";
  legendVisible = true;

  constructor(canvas: HTMLCanvasElement) {
    const context = canvas.getContext("2d");
    if (context === null) {
      throw new Error("the HUD canvas has no 2D context");
    }
    this.canvas = canvas;
    this.context = context;
  }

  sample(intervalMs: number): void {
    this.intervals.push(intervalMs);
    if (this.intervals.length > GRAPH_SAMPLES) {
      this.intervals.shift();
    }
  }

  setStats(stats: StatsReport, adapter: string): void {
    this.stats = stats;
    this.adapter = adapter;
  }

  setStatus(text: string | null): void {
    this.status = text;
  }

  setCaption(caption: Caption | null): void {
    this.caption = caption;
  }

  setTitle(title: Caption | null): void {
    this.title = title;
  }

  setVeil(opacity: number): void {
    this.veil = Math.min(1, Math.max(0, opacity));
  }

  setLegend(lines: string[]): void {
    this.legend = lines;
  }

  draw(): void {
    const ratio = window.devicePixelRatio || 1;
    const width = Math.max(1, Math.round(this.canvas.clientWidth * ratio));
    const height = Math.max(1, Math.round(this.canvas.clientHeight * ratio));
    if (this.canvas.width !== width || this.canvas.height !== height) {
      this.canvas.width = width;
      this.canvas.height = height;
    }
    const context = this.context;
    context.setTransform(ratio, 0, 0, ratio, 0, 0);
    context.clearRect(0, 0, width, height);
    const cssWidth = width / ratio;
    const cssHeight = height / ratio;
    const scale = Math.min(1.25, Math.max(0.8, Math.min(cssWidth, cssHeight) / 820));
    if (this.veil > 0) {
      context.fillStyle = `rgba(0, 0, 0, ${this.veil})`;
      context.fillRect(0, 0, cssWidth, cssHeight);
    }
    context.save();
    context.scale(scale, scale);
    if (this.mode === "full") {
      this.panel();
    } else if (this.mode === "compact") {
      this.compactPanel();
    }
    if (this.legendVisible && this.legend.length > 0) {
      this.legendBlock(cssHeight / scale);
    }
    if (this.caption !== null) {
      this.captionBlock(cssWidth / scale, cssHeight / scale, this.caption);
    }
    if (this.title !== null) {
      this.titleBlock(cssWidth / scale, cssHeight / scale, this.title);
    }
    context.restore();
  }

  private text(text: string, x: number, y: number, font: string, color: string, align: CanvasTextAlign = "left"): number {
    const context = this.context;
    context.font = font;
    context.fillStyle = color;
    context.textAlign = align;
    context.fillText(text, x, y);
    return context.measureText(text).width;
  }

  private rounded(x: number, y: number, width: number, height: number, radius: number, fill: string): void {
    const context = this.context;
    context.beginPath();
    context.roundRect(x, y, width, height, radius);
    context.fillStyle = fill;
    context.fill();
  }

  private panel(): void {
    const stats = this.stats;
    const x = 20;
    const width = 300;
    const passes = stats?.passes ?? [];
    const height = 248 + passes.length * 18 + (this.status === null ? 0 : 22);
    this.rounded(x - 4, 16, width + 8, height, 10, PANEL);
    let y = 40;
    this.text("ZENITH", x + 12, y, `600 10px ${SANS}`, DIM);
    this.text(stats === null ? "" : `${stats.width}×${stats.height}`, x + width - 12, y, `500 10px ${MONO}`, DIM, "right");
    y += 26;
    this.text(stats?.scene ?? "loading", x + 12, y, `600 22px ${SANS}`, INK);
    if (stats !== null) {
      const mode = stats.qualityMode === "auto" ? " · auto" : "";
      const scaleText = `${stats.quality}${mode} · scale ${fixed(stats.renderScale, 2)}${stats.load > 1 ? ` · load ×${stats.load}` : ""}`;
      this.text(scaleText, x + width - 12, y, `400 11px ${SANS}`, DIM, "right");
    }
    y += 30;
    const frame = stats?.intervalP50 ?? Number.NaN;
    const used = this.text(fixed(frame, 1), x + 12, y, `600 26px ${MONO}`, INK);
    this.text("ms frame", x + 18 + used, y, `400 11px ${SANS}`, DIM);
    this.text(`${fixed(stats?.fps ?? Number.NaN, 0)} fps`, x + width - 12, y, `500 13px ${MONO}`, INK, "right");
    y += 12;
    this.graph(x + 12, y, width - 24, 46);
    y += 66;
    this.metric(x + 12, y, "cpu", stats === null ? "–" : `${fixed(stats.cpuP50, 2)} ms`, "engine, per refresh");
    y += 20;
    const gpu = stats === null || !stats.gpuTiming ? "–" : `${fixed(stats.gpuP50, 2)} ms`;
    this.metric(x + 12, y, "gpu busy", gpu, "timestamps at current clock");
    y += 12;
    const total = passes.reduce((sum, pass) => sum + Math.max(0, pass.p50), 0);
    passes.forEach((pass, index) => {
      y += 18;
      const color = PASS_COLORS[index % PASS_COLORS.length] ?? BAR;
      this.text(pass.name, x + 12, y, `400 11px ${SANS}`, DIM);
      this.text(fixed(pass.p50, 2), x + 196, y, `500 11px ${MONO}`, INK, "right");
      const share = total > 0 ? Math.max(0, pass.p50) / total : 0;
      this.rounded(x + 206, y - 8, width - 218, 6, 3, FAINT);
      this.rounded(x + 206, y - 8, Math.max(2, (width - 218) * share), 6, 3, color);
    });
    y += 26;
    const memory = stats === null ? "–" : `${fixed(stats.memoryBytes / 1048576, 1)} MiB gpu`;
    this.text(stats === null ? "" : `${stats.drawCalls} draws · ${fixed(stats.triangles / 1000, 0)}k tris · ${memory}`, x + 12, y, `400 11px ${SANS}`, DIM);
    y += 18;
    this.text(this.adapter, x + 12, y, `400 10px ${SANS}`, DIM);
    if (this.status !== null) {
      y += 22;
      this.text(this.status, x + 12, y, `500 11px ${SANS}`, WARN);
    }
  }

  private compactPanel(): void {
    const stats = this.stats;
    const x = 20;
    const width = 300;
    this.rounded(x - 4, 16, width + 8, 106, 10, PANEL);
    this.text("ZENITH", x + 12, 40, `600 10px ${SANS}`, DIM);
    this.text(stats === null ? "" : `${stats.width}×${stats.height}`, x + width - 12, 40, `500 10px ${MONO}`, DIM, "right");
    this.text(stats?.scene ?? "loading", x + 12, 66, `600 22px ${SANS}`, INK);
    this.text(`${fixed(stats?.fps ?? Number.NaN, 0)} fps`, x + width - 12, 66, `500 13px ${MONO}`, INK, "right");
    const gpu = stats === null || !stats.gpuTiming ? "–" : fixed(stats.gpuP50, 2);
    const frame = fixed(stats?.intervalP50 ?? Number.NaN, 1);
    const cpu = fixed(stats?.cpuP50 ?? Number.NaN, 2);
    this.text(`frame ${frame} ms · gpu busy ${gpu} ms · cpu ${cpu} ms`, x + 12, 88, `400 11px ${SANS}`, DIM);
    this.text(this.adapter, x + 12, 106, `400 10px ${SANS}`, DIM);
  }

  private metric(x: number, y: number, label: string, value: string, note: string): void {
    this.text(label, x, y, `500 11px ${SANS}`, DIM);
    this.text(value, x + 120, y, `500 13px ${MONO}`, INK, "right");
    this.text(note, x + 132, y, `400 10px ${SANS}`, DIM);
  }

  private graph(x: number, y: number, width: number, height: number): void {
    const context = this.context;
    this.rounded(x, y, width, height, 4, "rgba(255, 255, 255, 0.04)");
    const ceiling = 50;
    const guide = (ms: number): number => y + height - (Math.min(ms, ceiling) / ceiling) * height;
    context.fillStyle = FAINT;
    for (const ms of [1000 / 60, 1000 / 30]) {
      context.fillRect(x, Math.round(guide(ms)), width, 1);
    }
    const step = width / GRAPH_SAMPLES;
    const offset = GRAPH_SAMPLES - this.intervals.length;
    this.intervals.forEach((ms, index) => {
      const top = guide(ms);
      context.fillStyle = ms > 1000 / 50 ? WARN : BAR;
      context.fillRect(x + (offset + index) * step, top, Math.max(1, step - 0.5), y + height - top);
    });
    this.text("16.7", x + width - 2, guide(1000 / 60) - 3, `400 9px ${MONO}`, DIM, "right");
    this.text("33.3", x + width - 2, guide(1000 / 30) - 3, `400 9px ${MONO}`, DIM, "right");
  }

  private legendBlock(height: number): void {
    const lineHeight = 17;
    const top = height - 20 - this.legend.length * lineHeight - 8;
    const width = this.legend.reduce((widest, line) => {
      this.context.font = `400 11px ${SANS}`;
      return Math.max(widest, this.context.measureText(line).width);
    }, 0);
    this.rounded(16, top, width + 24, this.legend.length * lineHeight + 14, 8, PANEL);
    this.legend.forEach((line, index) => {
      this.text(line, 28, top + 20 + index * lineHeight, `400 11px ${SANS}`, DIM);
    });
  }

  private captionBlock(width: number, height: number, caption: Caption): void {
    const x = width - 40;
    const context = this.context;
    const shade = context.createLinearGradient(0, height - 170, 0, height);
    shade.addColorStop(0, "rgba(0, 0, 0, 0)");
    shade.addColorStop(1, "rgba(0, 0, 0, 0.62)");
    context.fillStyle = shade;
    context.fillRect(0, height - 170, width, 170);
    context.save();
    context.shadowColor = "rgba(0, 0, 0, 0.85)";
    context.shadowBlur = 14;
    this.text(caption.title, x, height - 70, `600 34px ${SANS}`, INK, "right");
    this.text(caption.detail, x, height - 44, `400 15px ${SANS}`, "#c3cad8", "right");
    context.restore();
  }

  private titleBlock(width: number, height: number, title: Caption): void {
    const context = this.context;
    context.save();
    context.shadowColor = "rgba(0, 0, 0, 0.85)";
    context.shadowBlur = 18;
    context.letterSpacing = "0.3em";
    this.text(title.title, width / 2 + 9, height / 2 - 6, `600 60px ${SANS}`, INK, "center");
    context.letterSpacing = "0px";
    this.text(title.detail, width / 2, height / 2 + 34, `400 17px ${SANS}`, "#c3cad8", "center");
    context.restore();
  }
}
