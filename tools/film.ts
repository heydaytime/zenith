import { mkdir, rm } from "node:fs/promises";
import { join, resolve } from "node:path";

const zenith = resolve(import.meta.dir, "..");
const reports = join(zenith, "reports");
const media = join(zenith, "docs/media");
const FPS = 30;
const STEPS_PER_FRAME = 60 / FPS;
const SIZE = "1920x1080";
const LOOP_WIDTH = 960;
const LOOP_QUALITY = "60";
const FADE_SECONDS = 0.5;
const AT_ONCE = 2;
const PORT = 4320;
const SERVER_START_MS = 800;
const USAGE = "usage: bun tools/film.ts [CLIP]...  films every clip of docs/media/film.json, or only those named, then cuts reports/zenith.mp4 and docs/media/loop.webp";

type Clip = {
  name: string;
  show: string;
  seconds: number;
  cmd: string;
  then: string;
  keys: string[];
  after: number;
  length: number;
  loopFrom: number;
  loopTo: number;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function clip(value: unknown): Clip {
  if (isRecord(value)) {
    const { name, show, seconds, cmd, then, keys, after, length, loopFrom, loopTo } = value;
    if (typeof name === "string" && typeof show === "string" && typeof cmd === "string" && typeof then === "string") {
      const numbers = typeof seconds === "number" && typeof after === "number" && typeof length === "number";
      if (numbers && typeof loopFrom === "number" && typeof loopTo === "number" && Array.isArray(keys)) {
        return { name, show, seconds, cmd, then, keys: keys.filter((key) => typeof key === "string"), after, length, loopFrom, loopTo };
      }
    }
  }
  throw new Error("docs/media/film.json: each clip needs name, show, seconds, cmd, then, keys, after, length, loopFrom and loopTo");
}

async function clips(): Promise<Clip[]> {
  const listed: unknown = await Bun.file(join(media, "film.json")).json();
  if (!isRecord(listed) || !Array.isArray(listed.clips)) {
    throw new Error("docs/media/film.json needs clips");
  }
  return listed.clips.map(clip);
}

async function run(command: string[]): Promise<void> {
  const child = Bun.spawn(command, { cwd: zenith, stdout: "ignore", stderr: "pipe" });
  const said = await new Response(child.stderr).text();
  if ((await child.exited) !== 0) {
    throw new Error(`${command[0]} failed:\n${said.slice(-2000)}`);
  }
}

function frame(name: string, index: number): string {
  return join(reports, `film-${name}-${String(index).padStart(4, "0")}.png`);
}

async function film(one: Clip, port: number): Promise<void> {
  const label = `film-${one.name}`;
  const query = new URLSearchParams({
    show: one.show,
    seconds: String(one.seconds),
    cmd: one.cmd,
    then: one.then,
    keys: one.keys.join(","),
    after: String(one.after),
    size: SIZE,
    frames: String(Math.round(one.length * FPS)),
    every: String(STEPS_PER_FRAME),
    name: label,
  });
  await run(["bun", "tools/browse.ts", "--page", `shoot.html?${query}`, "--port", String(port), "--wait", `${label}.json`]);
  const report: unknown = await Bun.file(join(reports, `${label}.json`)).json();
  if (!isRecord(report) || report.error !== null) {
    throw new Error(`${one.name}: ${isRecord(report) ? String(report.error) : "the page posted no report"}`);
  }
  await Bun.write(Bun.stdout, `${one.name}\n`);
}

async function filmAll(wanted: readonly Clip[]): Promise<void> {
  await run(["bun", "tools/build.ts"]);
  const queue = [...wanted];
  const crew = Array.from({ length: AT_ONCE }, async (_, index) => {
    const port = PORT + index;
    const server = Bun.spawn(["bun", "tools/serve.ts", "--port", String(port)], { cwd: zenith, stdout: "ignore", stderr: "ignore" });
    try {
      await Bun.sleep(SERVER_START_MS);
      for (let next = queue.shift(); next !== undefined; next = queue.shift()) {
        await film(next, port);
      }
    } finally {
      server.kill();
      await server.exited;
    }
  });
  await Promise.all(crew);
}

async function cut(all: readonly Clip[]): Promise<void> {
  const inputs = all.flatMap(({ name }) => ["-framerate", String(FPS), "-i", join(reports, `film-${name}-%04d.png`)]);
  let last = "0:v";
  let start = 0;
  const fades = all.slice(1).map((_, index) => {
    start += (all[index]?.length ?? 0) - FADE_SECONDS;
    const next = `f${index}`;
    const step = `[${last}][${index + 1}:v]xfade=transition=fade:duration=${FADE_SECONDS}:offset=${start.toFixed(3)}[${next}]`;
    last = next;
    return step;
  });
  await run([
    "ffmpeg",
    "-y",
    ...inputs,
    ...["-filter_complex", [...fades, `[${last}]format=yuv420p[out]`].join(";"), "-map", "[out]"],
    ...["-c:v", "libx264", "-preset", "slow", "-crf", "17", "-movflags", "+faststart", join(reports, "zenith.mp4")],
  ]);
}

async function loop(all: readonly Clip[]): Promise<void> {
  const work = join(reports, "loop");
  await rm(work, { recursive: true, force: true });
  await mkdir(work, { recursive: true });
  const parts = all.filter(({ loopFrom, loopTo }) => loopTo > loopFrom);
  const inputs = parts.flatMap(({ name, loopFrom, loopTo }) => {
    const first = String(Math.round(loopFrom * FPS));
    return ["-framerate", String(FPS), "-start_number", first, "-t", String(loopTo - loopFrom), "-i", join(reports, `film-${name}-%04d.png`)];
  });
  const joined = parts.map((_, index) => `[${index}:v]scale=${LOOP_WIDTH}:-2:flags=lanczos,setsar=1[s${index}]`);
  const names = parts.map((_, index) => `[s${index}]`).join("");
  await run(["ffmpeg", "-y", ...inputs, "-filter_complex", `${joined.join(";")};${names}concat=n=${parts.length}:v=1[out]`, "-map", "[out]", join(work, "%05d.png")]);
  const frames = [...new Bun.Glob("*.png").scanSync({ cwd: work })].sort().map((name) => join(work, name));
  await run(["img2webp", "-loop", "0", "-kmin", "0", "-kmax", "1", "-lossy", "-q", LOOP_QUALITY, "-m", "4", "-d", String(Math.round(1000 / FPS)), ...frames, "-o", join(media, "loop.webp")]);
}

async function main(names: readonly string[]): Promise<void> {
  const all = await clips();
  const unknown = names.find((name) => !all.some((one) => one.name === name));
  if (unknown !== undefined) {
    throw new Error(`no clip ${unknown}; there are ${all.map(({ name }) => name).join(", ")}\n${USAGE}`);
  }
  await filmAll(names.length === 0 ? all : all.filter(({ name }) => names.includes(name)));
  const missing = [];
  for (const { name, length } of all) {
    if (!(await Bun.file(frame(name, Math.round(length * FPS) - 1)).exists())) {
      missing.push(name);
    }
  }
  if (missing.length > 0) {
    await Bun.write(Bun.stdout, `not cut: ${missing.join(", ")} not filmed yet\n`);
    return;
  }
  await Promise.all([cut(all), loop(all)]);
}

if (import.meta.main) {
  await main(Bun.argv.slice(2));
}
