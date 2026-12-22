import init, { Engine } from "zenith-web";

import { Session } from "./session";
import { DEMO_MOUNTS, leaveIfAsked, message, post, readStats, requireElement } from "./shared";

const STEP_MS = 1000 / 60;
const SIZE: [number, number] = [320, 180];
const MOVED = 1.5;

type Check = { name: string; passed: boolean; detail: Record<string, unknown> };

const testCanvas = requireElement("test", HTMLCanvasElement);
const controlCanvas = requireElement("control", HTMLCanvasElement);
const liveCanvas = requireElement("live", HTMLCanvasElement);
const log = requireElement("log", HTMLPreElement);
const params = new URLSearchParams(location.search);
const scene = params.get("scene") ?? "lab";
const pageErrors: string[] = [];
window.addEventListener("error", (event) => pageErrors.push(event.message));
window.addEventListener("unhandledrejection", (event) => pageErrors.push(message(event.reason)));

function frames(count: number): Promise<number> {
  return new Promise((done) => {
    let left = count;
    const step = (now: number): void => {
      left -= 1;
      if (left <= 0) {
        done(now);
      } else {
        requestAnimationFrame(step);
      }
    };
    requestAnimationFrame(step);
  });
}

function pixels(canvas: HTMLCanvasElement): Uint8ClampedArray {
  const copy = document.createElement("canvas");
  copy.width = canvas.width;
  copy.height = canvas.height;
  const context = copy.getContext("2d");
  if (context === null) {
    throw new Error("no 2D context for the comparison");
  }
  context.drawImage(canvas, 0, 0);
  return context.getImageData(0, 0, copy.width, copy.height).data;
}

function difference(a: Uint8ClampedArray, b: Uint8ClampedArray): number {
  let total = 0;
  for (let index = 0; index < a.length; index += 4) {
    total += Math.abs((a[index] ?? 0) - (b[index] ?? 0)) + Math.abs((a[index + 1] ?? 0) - (b[index + 1] ?? 0)) + Math.abs((a[index + 2] ?? 0) - (b[index + 2] ?? 0));
  }
  return total / ((a.length / 4) * 3);
}

function inputLog(engine: Engine): Record<string, number> {
  const values = new Float32Array(7);
  engine.input_log(values);
  const [downs = 0, moves = 0, ups = 0, wheel = 0, pinchLog = 0, keys = 0, touches = 0] = values;
  return { downs, moves, ups, wheel, pinchLog, keys, touches };
}

function pointer(target: HTMLCanvasElement, type: string, id: number, kind: string, dx: number, dy: number, buttons: number): void {
  const rect = target.getBoundingClientRect();
  target.dispatchEvent(
    new PointerEvent(type, {
      pointerId: id,
      pointerType: kind,
      isPrimary: id === 1,
      clientX: rect.left + rect.width / 2 + dx,
      clientY: rect.top + rect.height / 2 + dy,
      button: 0,
      buttons,
      bubbles: true,
      cancelable: true,
    }),
  );
}

type Gesture = (target: HTMLCanvasElement, frame: number) => void;

const gestures: Record<string, Gesture> = {
  none: () => {},
  drag: (target, frame) => {
    if (frame === 2) {
      pointer(target, "pointerdown", 1, "mouse", 0, 0, 1);
    } else if (frame > 2 && frame <= 12) {
      pointer(target, "pointermove", 1, "mouse", (frame - 2) * 18, (frame - 2) * 4, 1);
    } else if (frame === 13) {
      pointer(target, "pointerup", 1, "mouse", 180, 40, 0);
    }
  },
  wheel: (target, frame) => {
    if (frame >= 2 && frame < 8) {
      target.dispatchEvent(new WheelEvent("wheel", { deltaY: -24, bubbles: true, cancelable: true }));
    }
  },
  trackpadPinch: (target, frame) => {
    if (frame >= 2 && frame < 8) {
      target.dispatchEvent(new WheelEvent("wheel", { deltaY: -4, ctrlKey: true, bubbles: true, cancelable: true }));
    }
  },
  touchPinch: (target, frame) => {
    if (frame === 2) {
      pointer(target, "pointerdown", 1, "touch", -30, 0, 1);
      pointer(target, "pointerdown", 2, "touch", 30, 0, 1);
    } else if (frame > 2 && frame <= 10) {
      const spread = 30 + (frame - 2) * 4;
      pointer(target, "pointermove", 1, "touch", -spread, 0, 1);
      pointer(target, "pointermove", 2, "touch", spread, 0, 1);
    } else if (frame === 11) {
      pointer(target, "pointerup", 1, "touch", -62, 0, 0);
      pointer(target, "pointerup", 2, "touch", 62, 0, 0);
    }
  },
  keys: (_target, frame) => {
    if (frame === 2) {
      window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyW", key: "w", bubbles: true }));
      window.dispatchEvent(new KeyboardEvent("keydown", { code: "ArrowLeft", key: "ArrowLeft", bubbles: true }));
    } else if (frame === 6) {
      window.dispatchEvent(new KeyboardEvent("keyup", { code: "KeyW", key: "w", bubbles: true }));
      window.dispatchEvent(new KeyboardEvent("keyup", { code: "ArrowLeft", key: "ArrowLeft", bubbles: true }));
    }
  },
};

async function engineAt(canvas: HTMLCanvasElement): Promise<Engine> {
  const engine = await Engine.create(canvas, { scene, mounts: DEMO_MOUNTS });
  engine.set_fixed_size(SIZE[0], SIZE[1]);
  engine.set_quality("full");
  return engine;
}

async function inputCheck(name: string, gesture: Gesture): Promise<Check> {
  const test = await engineAt(testCanvas);
  const control = await engineAt(controlCanvas);
  try {
    while (!test.ready || !control.ready) {
      test.frame(0);
      control.frame(0);
      await frames(1);
    }
    let difference_ = 0;
    for (let frame = 0; frame <= 40; frame += 1) {
      gesture(testCanvas, frame);
      test.frame(frame * STEP_MS);
      control.frame(frame * STEP_MS);
      if (frame === 40) {
        difference_ = difference(pixels(testCanvas), pixels(controlCanvas));
      }
    }
    const logged = inputLog(test);
    const moved = difference_ > MOVED;
    const expectMove = name !== "none" && name !== "keys";
    const keysSeen = name !== "keys" || (logged["keys"] ?? 0) >= 2;
    return { name: `input.${name}`, passed: moved === expectMove && keysSeen, detail: { meanAbsDifference: difference_, threshold: MOVED, log: logged } };
  } finally {
    test.free();
    control.free();
  }
}

async function pauseCheck(): Promise<Check> {
  const session = await Session.open(liveCanvas, scene, "high-performance");
  try {
    session.settings.quality = "full";
    session.apply();
    session.engine.start();
    await session.clock.after(500);
    session.engine.reset_stats();
    const before = readStats(session.engine).frames;
    window.scrollTo(0, 2500);
    await frames(10);
    const pausedFrames = readStats(session.engine).frames;
    const paused = session.engine.paused;
    await frames(60);
    const stillPaused = readStats(session.engine).frames;
    window.scrollTo(0, 0);
    await session.clock.after(700);
    const after = readStats(session.engine);
    return {
      name: "pause.offscreen",
      passed: paused && stillPaused === pausedFrames && after.frames > stillPaused + 20 && after.intervalP99 < 50,
      detail: { before, pausedFrames, paused, stillPaused, resumedFrames: after.frames, intervalP99AfterResume: after.intervalP99 },
    };
  } finally {
    session.engine.free();
  }
}

async function resizeCheck(): Promise<Check> {
  const session = await Session.open(liveCanvas, scene, "high-performance");
  try {
    session.engine.start();
    await session.clock.after(300);
    const seen: { expected: number[]; canvas: number[] }[] = [];
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const box = entry.devicePixelContentBoxSize?.[0];
        const expected = box === undefined
          ? [Math.round(entry.contentRect.width * devicePixelRatio), Math.round(entry.contentRect.height * devicePixelRatio)]
          : [box.inlineSize, box.blockSize];
        seen.push({ expected, canvas: [liveCanvas.width, liveCanvas.height] });
      }
    });
    observer.observe(liveCanvas);
    await frames(3);
    liveCanvas.style.width = "500px";
    liveCanvas.style.height = "300px";
    await frames(3);
    observer.disconnect();
    const last = seen.at(-1);
    const stats = readStats(session.engine);
    const matched = last !== undefined && last.expected[0] === last.canvas[0] && last.expected[1] === last.canvas[1];
    return {
      name: "resize.before-paint",
      passed: matched && stats.width === liveCanvas.width && stats.height === liveCanvas.height,
      detail: { observations: seen, surface: [stats.width, stats.height] },
    };
  } finally {
    liveCanvas.style.width = "";
    liveCanvas.style.height = "";
    session.engine.free();
  }
}

async function deviceLossCheck(): Promise<Check> {
  const session = await Session.open(liveCanvas, scene, "high-performance");
  const failures: string[] = [];
  session.onFailure = (text) => failures.push(text);
  try {
    session.engine.start();
    await session.clock.after(300);
    const first = session.engine;
    first.lose_device();
    const deadline = performance.now() + 5000;
    while (session.recreations === 0 && performance.now() < deadline) {
      await frames(1);
    }
    await session.recreating;
    const replaced = session.engine !== first;
    const resumedAt = session.clock.now;
    await session.clock.after(300);
    const stats = readStats(session.engine);
    return {
      name: "device-loss.recreate",
      passed: replaced && failures.length === 0 && stats.frames > 5 && session.clock.now > resumedAt,
      detail: { recreations: session.recreations, lost: session.lostMessages, failures, framesAfter: stats.frames },
    };
  } finally {
    session.engine.free();
  }
}

async function dropCheck(): Promise<Check> {
  const errorsBefore = pageErrors.length;
  const created: string[] = [];
  const revoked: string[] = [];
  const createObjectURL = URL.createObjectURL.bind(URL);
  const revokeObjectURL = URL.revokeObjectURL.bind(URL);
  URL.createObjectURL = (object: Blob | MediaSource) => {
    const url = createObjectURL(object);
    created.push(url);
    return url;
  };
  URL.revokeObjectURL = (url: string) => {
    revoked.push(url);
    revokeObjectURL(url);
  };
  let power = "";
  try {
    const engine = await Engine.create(liveCanvas, { scene, power: "low-power", mounts: DEMO_MOUNTS });
    power = engine.power_preference;
    engine.start();
    await frames(5);
    engine.free();
  } finally {
    URL.createObjectURL = createObjectURL;
    URL.revokeObjectURL = revokeObjectURL;
  }
  pointer(liveCanvas, "pointerdown", 1, "mouse", 0, 0, 1);
  pointer(liveCanvas, "pointermove", 1, "mouse", 10, 0, 1);
  pointer(liveCanvas, "pointerup", 1, "mouse", 10, 0, 0);
  liveCanvas.dispatchEvent(new WheelEvent("wheel", { deltaY: 10, bubbles: true, cancelable: true }));
  window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyA", bubbles: true }));
  liveCanvas.style.width = "600px";
  window.scrollTo(0, 2000);
  await frames(10);
  window.scrollTo(0, 0);
  liveCanvas.style.width = "";
  await frames(10);
  return {
    name: "drop.listeners-removed",
    passed:
      pageErrors.length === errorsBefore &&
      power === "low-power" &&
      created.length > 0 &&
      created.every((url) => revoked.includes(url)),
    detail: { errorsAfterFree: pageErrors.slice(errorsBefore), powerPreference: power, objectUrls: { created, revoked } },
  };
}

async function printCheck(): Promise<Check> {
  const engine = await Engine.create(liveCanvas, { scene: "magazine", input: false, mounts: DEMO_MOUNTS });
  try {
    const print = new OffscreenCanvas(256, 320);
    const context = print.getContext("2d");
    if (context === null) {
      throw new Error("no 2d context for a print");
    }
    context.fillStyle = "#b3261e";
    context.fillRect(0, 0, print.width, print.height);
    const before = readStats(engine).memoryBytes;
    engine.print(16, print);
    print.width = 0;
    let waited = 0;
    while (!engine.ready && waited < 120) {
      waited += 1;
      engine.frame(waited * STEP_MS);
      await frames(1);
    }
    const after = readStats(engine).memoryBytes;
    let refused = "";
    try {
      engine.print(17, print);
    } catch (error) {
      refused = message(error);
    }
    return {
      name: "print.copies-at-once",
      passed: engine.ready && after > before && refused.includes("the canvas is 0x320") && engine.failure === undefined,
      detail: { framesToReady: waited, memoryBefore: before, memoryAfter: after, refused },
    };
  } finally {
    engine.free();
  }
}

async function main(): Promise<void> {
  await init();
  const checks: Check[] = [];
  for (const [name, gesture] of Object.entries(gestures)) {
    checks.push(await inputCheck(name, gesture));
    log.textContent = checks.map((check) => `${check.passed ? "pass" : "FAIL"} ${check.name}`).join("\n");
  }
  for (const check of [pauseCheck, resizeCheck, deviceLossCheck, dropCheck, printCheck]) {
    try {
      checks.push(await check());
    } catch (error) {
      checks.push({ name: check.name, passed: false, detail: { error: message(error) } });
    }
    log.textContent = checks.map((entry) => `${entry.passed ? "pass" : "FAIL"} ${entry.name}`).join("\n");
  }
  const report = { userAgent: navigator.userAgent, scene, passed: checks.every((check) => check.passed), checks, pageErrors };
  await post(`/report?name=${encodeURIComponent(params.get("name") ?? "check")}`, JSON.stringify(report, null, 2), "application/json");
  leaveIfAsked();
}

main().catch(async (error: unknown) => {
  log.textContent = `checks failed: ${message(error)}`;
  await post(`/report?name=${encodeURIComponent(params.get("name") ?? "check")}`, JSON.stringify({ error: message(error), pageErrors }), "application/json");
});
