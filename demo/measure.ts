import type { Session } from "./session";
import { type PassReport, isRecord, percentile, readStats } from "./shared";

export type IntervalSummary = {
  count: number;
  mean: number;
  p50: number;
  p95: number;
  p99: number;
  max: number;
  dropped: number;
};

export type EntrySummary = { supported: boolean; count: number; totalMs: number; maxMs: number; blockingMs: number };

export type HeapSample = { usedBytes: number; totalBytes: number; limitBytes: number };

export type HeadroomStep = {
  load: number;
  intervalP50: number;
  intervalP95: number;
  backlogMs: number;
  cpuP50: number;
  gpuP50: number;
  gpuSamples: number;
  passes: PassReport[];
  passed: boolean;
};

export type Headroom = {
  refreshMs: number;
  baselineP95: number;
  thresholdP95: number;
  capacity: number;
  msPerFrameAtCapacity: number;
  gpuP50AtOneFrame: number;
  gpuP50AtCapacity: number;
  steps: HeadroomStep[];
};

export function summarize(intervals: readonly number[], refreshMs: number): IntervalSummary {
  const total = intervals.reduce((sum, value) => sum + value, 0);
  return {
    count: intervals.length,
    mean: intervals.length > 0 ? total / intervals.length : Number.NaN,
    p50: percentile(intervals, 0.5),
    p95: percentile(intervals, 0.95),
    p99: percentile(intervals, 0.99),
    max: intervals.reduce((max, value) => Math.max(max, value), 0),
    dropped: intervals.reduce((sum, value) => sum + Math.max(0, Math.round(value / refreshMs) - 1), 0),
  };
}

export function calibrateRefresh(frames: number): Promise<number> {
  return new Promise((done) => {
    const stamps: number[] = [];
    const step = (now: number): void => {
      stamps.push(now);
      if (stamps.length > frames) {
        const intervals = stamps.slice(1).map((stamp, index) => stamp - (stamps[index] ?? stamp));
        done(percentile(intervals, 0.5));
      } else {
        requestAnimationFrame(step);
      }
    };
    requestAnimationFrame(step);
  });
}

export class IntervalRecorder {
  private readonly intervals: number[] = [];
  private last: number | null = null;
  private readonly detach: () => void;

  constructor(session: Session) {
    this.detach = session.clock.on((now) => {
      if (this.last !== null) {
        this.intervals.push(now - this.last);
      }
      this.last = now;
    });
  }

  finish(): number[] {
    this.detach();
    return this.intervals;
  }
}

export class EntryRecorder {
  private readonly entries: PerformanceEntry[] = [];
  private readonly observer: PerformanceObserver | null;
  readonly supported: boolean;

  constructor(type: string) {
    this.supported = typeof PerformanceObserver !== "undefined" && PerformanceObserver.supportedEntryTypes.includes(type);
    this.observer = this.supported ? new PerformanceObserver((list) => this.entries.push(...list.getEntries())) : null;
    this.observer?.observe({ type, buffered: false });
  }

  finish(): EntrySummary {
    if (this.observer !== null) {
      this.entries.push(...this.observer.takeRecords());
      this.observer.disconnect();
    }
    const blocking = (entry: PerformanceEntry): number =>
      "blockingDuration" in entry && typeof entry.blockingDuration === "number" ? entry.blockingDuration : 0;
    return {
      supported: this.supported,
      count: this.entries.length,
      totalMs: this.entries.reduce((sum, entry) => sum + entry.duration, 0),
      maxMs: this.entries.reduce((max, entry) => Math.max(max, entry.duration), 0),
      blockingMs: this.entries.reduce((sum, entry) => sum + blocking(entry), 0),
    };
  }
}

export function heap(): HeapSample | null {
  if (!("memory" in performance)) {
    return null;
  }
  const memory: unknown = performance.memory;
  if (!isRecord(memory)) {
    return null;
  }
  const { usedJSHeapSize, totalJSHeapSize, jsHeapSizeLimit } = memory;
  if (typeof usedJSHeapSize !== "number" || typeof totalJSHeapSize !== "number" || typeof jsHeapSizeLimit !== "number") {
    return null;
  }
  return { usedBytes: usedJSHeapSize, totalBytes: totalJSHeapSize, limitBytes: jsHeapSizeLimit };
}

export type HeadroomOptions = { settleMs: number; windowMs: number; maxLoad: number; degrade: number };

async function backlog(session: Session): Promise<number> {
  const started = performance.now();
  await session.engine.work_done();
  return performance.now() - started;
}

async function step(session: Session, load: number, options: HeadroomOptions): Promise<Omit<HeadroomStep, "passed">> {
  session.settings.load = load;
  session.engine.set_load(load);
  await session.clock.after(options.settleMs);
  session.engine.reset_stats();
  const recorder = new IntervalRecorder(session);
  await session.clock.after(options.windowMs);
  const intervals = recorder.finish();
  const stats = readStats(session.engine);
  return {
    load,
    intervalP50: percentile(intervals, 0.5),
    intervalP95: percentile(intervals, 0.95),
    backlogMs: await backlog(session),
    cpuP50: stats.cpuP50,
    gpuP50: stats.gpuP50,
    gpuSamples: stats.gpuSamples,
    passes: stats.passes,
  };
}

export async function headroom(
  session: Session,
  refreshMs: number,
  options: HeadroomOptions,
  progress: (text: string) => void,
): Promise<Headroom> {
  const steps: HeadroomStep[] = [];
  const base = await step(session, 1, options);
  const thresholdP95 = base.intervalP95 * (1 + options.degrade);
  const judge = (result: Omit<HeadroomStep, "passed">): HeadroomStep => {
    const passed = result.intervalP95 <= thresholdP95 && result.backlogMs <= 2 * refreshMs;
    const judged = { ...result, passed };
    steps.push(judged);
    progress(`headroom ×${result.load}: p95 ${result.intervalP95.toFixed(2)} ms, backlog ${result.backlogMs.toFixed(1)} ms ${passed ? "ok" : "degraded"}`);
    return judged;
  };
  const first = judge(base);
  let good = first.passed ? 1 : 0;
  let bad = options.maxLoad + 1;
  for (let load = 2; good > 0 && load <= options.maxLoad; load *= 2) {
    if (judge(await step(session, load, options)).passed) {
      good = load;
    } else {
      bad = load;
      break;
    }
  }
  while (good > 0 && bad - good > 1 && good < options.maxLoad) {
    const mid = Math.floor((good + bad) / 2);
    if (judge(await step(session, mid, options)).passed) {
      good = mid;
    } else {
      bad = mid;
    }
  }
  session.settings.load = 1;
  session.engine.set_load(1);
  const atCapacity = steps.find((entry) => entry.load === good);
  return {
    refreshMs,
    baselineP95: base.intervalP95,
    thresholdP95,
    capacity: good,
    msPerFrameAtCapacity: good > 0 ? refreshMs / good : Number.NaN,
    gpuP50AtOneFrame: base.gpuP50,
    gpuP50AtCapacity: atCapacity?.gpuP50 ?? Number.NaN,
    steps,
  };
}
