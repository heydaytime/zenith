import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const zenith = resolve(import.meta.dir, "..");
const media = join(zenith, "docs/media");
const SIZE = "1920x1080";
const QUALITY = "86";
const AT_ONCE = 3;
const PORT = 4319;
const SERVER_START_MS = 800;
const USAGE = "usage: bun tools/pictures.ts [NAME]...";

type Rendered = { scene: string; frames: number; commands: string[] };
type Shown = { show: string; seconds: number; keys: string[]; after: number };
type Print = { print: string; size: string; to: string };
type Picture = Rendered | Shown | Print;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isWords(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((word) => typeof word === "string");
}

function picture(name: string, value: unknown): Picture {
  if (isRecord(value) && typeof value.scene === "string" && typeof value.frames === "number" && isWords(value.commands)) {
    return { scene: value.scene, frames: value.frames, commands: value.commands };
  }
  if (isRecord(value) && typeof value.show === "string" && typeof value.seconds === "number" && isWords(value.keys) && typeof value.after === "number") {
    return { show: value.show, seconds: value.seconds, keys: value.keys, after: value.after };
  }
  if (isRecord(value) && typeof value.print === "string" && typeof value.to === "string" && typeof value.size === "string") {
    return { print: value.print, size: value.size, to: value.to };
  }
  throw new Error(
    `docs/media/pictures.json: ${name} needs a scene, frames and commands; a show, seconds, keys and after; or a print, size and to`,
  );
}

async function pictures(): Promise<Map<string, Picture>> {
  const listed: unknown = await Bun.file(join(media, "pictures.json")).json();
  if (!isRecord(listed)) {
    throw new Error("docs/media/pictures.json must map a name to a picture");
  }
  return new Map(Object.entries(listed).map(([name, value]): [string, Picture] => [name, picture(name, value)]));
}

async function run(command: string[]): Promise<void> {
  const child = Bun.spawn(command, { cwd: zenith, stdout: "ignore", stderr: "pipe" });
  const said = await new Response(child.stderr).text();
  if ((await child.exited) !== 0) {
    throw new Error(`${command[0]} failed:\n${said}`);
  }
}

async function keep(name: string, png: string, to = join(media, `${name}.webp`), resize: string[] = []): Promise<void> {
  await run(["cwebp", "-quiet", "-q", QUALITY, "-m", "6", ...resize, png, "-o", to]);
  await Bun.write(Bun.stdout, `${name}\n`);
}

async function render(name: string, { scene, frames, commands }: Rendered, scratch: string): Promise<void> {
  const png = join(scratch, `${name}.png`);
  await run([
    join(zenith, "target/release/zenith-shot"),
    ...["--scene", scene, "--size", SIZE, "--frames", String(frames), "--out", png],
    ...commands.flatMap((command) => ["--cmd", command]),
  ]);
  await keep(name, png);
}

async function photograph(name: string, picture: Shown | Print): Promise<void> {
  const label = `picture-${name}`;
  const query = new URLSearchParams(
    "print" in picture
      ? { print: picture.print, name: label }
      : { show: picture.show, seconds: String(picture.seconds), keys: picture.keys.join(","), after: String(picture.after), size: SIZE, name: label },
  );
  await run(["bun", "tools/browse.ts", "--page", `shoot.html?${query}`, "--port", String(PORT), "--wait", `${label}.json`]);
  const report: unknown = await Bun.file(join(zenith, "reports", `${label}.json`)).json();
  if (!isRecord(report) || report.error !== null) {
    throw new Error(`${name}: ${isRecord(report) ? String(report.error) : "the page posted no report"}`);
  }
  const png = join(zenith, "reports", `${label}.png`);
  if ("print" in picture) {
    await keep(name, png, join(zenith, picture.to), ["-resize", ...picture.size.split("x")]);
  } else {
    await keep(name, png);
  }
}

async function photographAll(shown: readonly [string, Shown | Print][]): Promise<void> {
  if (shown.length === 0) {
    return;
  }
  await run(["bun", "tools/build.ts"]);
  const server = Bun.spawn(["bun", "tools/serve.ts", "--port", String(PORT)], { cwd: zenith, stdout: "ignore", stderr: "ignore" });
  try {
    await Bun.sleep(SERVER_START_MS);
    for (const [name, one] of shown) {
      await photograph(name, one);
    }
  } finally {
    server.kill();
    await server.exited;
  }
}

async function renderAll(rendered: readonly [string, Rendered][]): Promise<void> {
  if (rendered.length === 0) {
    return;
  }
  await run(["cargo", "build", "--release", "-p", "zenith-shot"]);
  const queue = [...rendered];
  const scratch = await mkdtemp(join(tmpdir(), "zenith-pictures-"));
  try {
    const worker = async (): Promise<void> => {
      for (let next = queue.shift(); next !== undefined; next = queue.shift()) {
        await render(next[0], next[1], scratch);
      }
    };
    await Promise.all(Array.from({ length: AT_ONCE }, worker));
  } finally {
    await rm(scratch, { recursive: true });
  }
}

async function main(wanted: readonly string[]): Promise<void> {
  const all = await pictures();
  const rendered: [string, Rendered][] = [];
  const shown: [string, Shown | Print][] = [];
  for (const name of wanted.length === 0 ? all.keys() : wanted) {
    const one = all.get(name);
    if (one === undefined) {
      throw new Error(`no picture ${name} in docs/media/pictures.json\n${USAGE}`);
    }
    if ("scene" in one) {
      rendered.push([name, one]);
    } else {
      shown.push([name, one]);
    }
  }
  await renderAll(rendered);
  await photographAll(shown);
}

await main(Bun.argv.slice(2));
