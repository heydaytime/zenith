import init, { Engine } from "zenith-web";

import { type Command, sendAll, surface } from "../site/show";
import { SHOWS } from "../site/shows";
import { cover, loadPictures, pages, spine } from "../site/shows/magazine-prints";
import { DEMO_MOUNTS, message, nextFrame, parseCommands, parseSize, post, requireElement } from "./shared";

const STEP_MS = 1000 / 60;
const READY_LIMIT_FRAMES = 3600;

const canvas = requireElement("zenith", HTMLCanvasElement);
const params = new URLSearchParams(location.search);
const id = params.get("show") ?? "";
const name = params.get("name") ?? id;
const seconds = Number(params.get("seconds") ?? "4");
const frames = Number(params.get("frames") ?? "1");
const every = Number(params.get("every") ?? "1");
const view = params.get("view");
const keys = (params.get("keys") ?? "").split(",").filter((key) => key.length > 0);
const KEY_EVERY = 0.9;
const after = Number(params.get("after") ?? String(KEY_EVERY));
const printed = params.get("print");
const then = parseCommands(params.get("then") ?? "");

async function picture(ground: string): Promise<Blob> {
  const [copy, c] = surface(canvas.width, canvas.height);
  c.fillStyle = ground;
  c.fillRect(0, 0, copy.width, copy.height);
  c.drawImage(canvas, 0, 0);
  return copy.convertToBlob({ type: "image/png" });
}

async function print(face: string): Promise<string[]> {
  const pictures = await loadPictures("media/");
  const faces = new Map([["cover", cover(pictures)], ["spine", spine()], ...pages(pictures).map((page, index): [string, OffscreenCanvas] => [`page${index + 1}`, page])]);
  const found = faces.get(face);
  if (found === undefined) {
    throw new Error(`no print ${face}; there are ${[...faces.keys()].join(", ")}`);
  }
  await post(`/shot?name=${encodeURIComponent(name)}`, await found.convertToBlob({ type: "image/png" }), "image/png");
  return [name];
}

async function shoot(): Promise<string[]> {
  const show = SHOWS.find((candidate) => candidate.id === id);
  if (show === undefined) {
    throw new Error(`no show ${id}; there are ${SHOWS.map((candidate) => candidate.id).join(", ")}`);
  }
  const [width, height] = parseSize(params.get("size")) ?? [1920, 1080];
  canvas.style.width = `${width}px`;
  canvas.style.height = `${height}px`;
  await init();
  const engine = await Engine.create(canvas, { scene: show.scene, mounts: DEMO_MOUNTS, transparent: show.transparent, input: false, size: [width, height] });
  engine.set_fixed_size(width, height);
  engine.set_quality("full");
  sendAll(engine, show.opening);
  const chosen: readonly Command[] = show.views.find((candidate) => candidate.name === view)?.commands ?? [];
  sendAll(engine, chosen);
  const driver = await show.drive?.(engine, canvas);
  for (const [command, values] of parseCommands(params.get("cmd") ?? "")) {
    engine.command(command, values);
  }
  let now = 1000;
  for (let frame = 0; !engine.ready; frame += 1) {
    if (frame > READY_LIMIT_FRAMES) {
      throw new Error(`${id} was not ready after ${READY_LIMIT_FRAMES} frames`);
    }
    driver?.tick(now);
    engine.frame(now);
    now += 1;
    await nextFrame();
  }
  const steps = Math.round((seconds * 1000) / STEP_MS);
  const pressAt = keys.map((_, index) => steps - Math.round((((keys.length - 1 - index) * KEY_EVERY + after) * 1000) / STEP_MS));
  const saved: string[] = [];
  for (let step = 0; step <= steps + (frames - 1) * every; step += 1) {
    now += STEP_MS;
    const key = keys[pressAt.indexOf(step)];
    if (step === steps) {
      for (const [command, values] of then) {
        engine.command(command, values);
      }
    }
    if (key !== undefined) {
      window.dispatchEvent(new KeyboardEvent("keydown", { key }));
    }
    driver?.tick(now);
    engine.frame(now);
    if (step >= steps && (step - steps) % every === 0) {
      const label = frames === 1 ? name : `${name}-${String(saved.length).padStart(4, "0")}`;
      await post(`/shot?name=${encodeURIComponent(label)}`, await picture(show.ground), "image/png");
      saved.push(label);
    } else if (step % 4 === 0) {
      await nextFrame();
    }
  }
  return saved;
}

let report: { saved: string[]; error: string | null };
try {
  report = { saved: await (printed === null ? shoot() : print(printed)), error: null };
} catch (error) {
  report = { saved: [], error: message(error) };
}
await post(`/report?name=${encodeURIComponent(name)}`, JSON.stringify(report), "application/json");
