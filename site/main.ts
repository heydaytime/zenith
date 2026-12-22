import init from "zenith-web";

import type { Command, Show } from "./show";
import { SHOWS } from "./shows";
import { Stage } from "./stage";

const READ_EVERY_MS = 500;
const SETTLING_MS = 1500;

function element<T extends HTMLElement>(id: string, kind: new () => T): T {
  const found = document.getElementById(id);
  if (!(found instanceof kind)) {
    throw new Error(`#${id} is missing or is not a ${kind.name}`);
  }
  return found;
}

const room = element("room", HTMLElement);
const poster = element("poster", HTMLImageElement);
const title = element("title", HTMLHeadingElement);
const line = element("line", HTMLParagraphElement);
const hint = element("hint", HTMLParagraphElement);
const views = element("views", HTMLDivElement);
const list = element("shows", HTMLElement);
const reading = element("reading", HTMLParagraphElement);

const buttons = new Map(
  SHOWS.map((show): [Show, HTMLButtonElement] => {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = show.name;
    button.addEventListener("click", () => {
      location.hash = show.id;
    });
    list.append(button);
    return [show, button];
  }),
);

let stage: Stage | null = null;
let turn: Promise<void> = Promise.resolve();
let wanted: Show | null = null;
let openedAt = 0;

function asked(): Show {
  const id = location.hash.slice(1);
  const found = SHOWS.find((show) => show.id === id) ?? SHOWS[0];
  if (found === undefined) {
    throw new Error("the site has no scenes");
  }
  return found;
}

function stillPicture(): void {
  hint.textContent = "This is a still picture. It moves in a browser with WebGPU.";
  views.replaceChildren();
  reading.textContent = "";
}

function failed(reason: unknown): void {
  console.error(reason);
  stillPicture();
}

function gestures(text: string): string {
  return matchMedia("(pointer: coarse)").matches ? text.replace("Scroll", "Pinch").replace(", or use the arrow keys", "") : text;
}

async function look(show: Show, commands: readonly Command[]): Promise<void> {
  await turn;
  if (wanted === show) {
    stage?.send(commands);
  }
}

function describe(show: Show): void {
  document.title = `${show.name} · Zenith`;
  document.body.dataset.ink = show.ink;
  document.body.style.backgroundColor = show.ground;
  poster.src = `media/${show.picture}.webp`;
  title.textContent = show.name;
  line.textContent = show.line;
  hint.textContent = gestures(show.hint);
  reading.textContent = "";
  views.replaceChildren(
    ...show.views.map((view) => {
      const button = document.createElement("button");
      button.type = "button";
      button.textContent = view.name;
      button.addEventListener("click", () => void look(show, view.commands));
      return button;
    }),
  );
  for (const [other, button] of buttons) {
    button.setAttribute("aria-current", String(other === show));
    if (other === show) {
      button.scrollIntoView({ block: "nearest", inline: "center" });
    }
  }
}

async function present(show: Show): Promise<void> {
  if (wanted !== show) {
    return;
  }
  const before = stage;
  stage = null;
  await before?.close();
  try {
    stage = await Stage.open(show, room, failed);
    openedAt = performance.now();
  } catch (error) {
    failed(error);
  }
}

function go(): void {
  const show = asked();
  if (show === wanted) {
    return;
  }
  wanted = show;
  describe(show);
  turn = turn.then(() => present(show));
}

function read(): void {
  if (stage === null || performance.now() - openedAt < SETTLING_MS) {
    return;
  }
  const { fps, gpuMs, width, height } = stage.read();
  const gpu = gpuMs === null ? "" : `${gpuMs.toFixed(1)} ms on the GPU, `;
  reading.textContent = `${Math.round(fps)} frames a second, ${gpu}${width} × ${height}`;
}

window.addEventListener("hashchange", go);
window.addEventListener("keydown", (event) => {
  const show = SHOWS[Number(event.key) - 1];
  if (show !== undefined && !event.metaKey && !event.ctrlKey && !event.altKey) {
    location.hash = show.id;
  }
});

if ("gpu" in navigator) {
  await init();
  go();
  setInterval(read, READ_EVERY_MS);
} else {
  const still = (): void => {
    describe(asked());
    stillPicture();
  };
  window.addEventListener("hashchange", still);
  still();
}
