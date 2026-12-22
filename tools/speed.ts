import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const zenith = resolve(import.meta.dir, "..");
const record = join(zenith, "docs/speed.json");
const readme = join(zenith, "README.md");
const SIZES = ["1920x1080", "3840x2160"];
const ROUNDS = 3;
const SECONDS = "1";

type Timed = { scene: string; what: string; commands: string[] };
type Row = { what: string; gpuMs: number[] };
type Speed = { adapter: string; rows: Row[] };

const TIMED: readonly Timed[] = [
  { scene: "planet", what: "Earth, with its air and streamed ground", commands: ["drift=0", "view=36,16,1600,60,45"] },
  { scene: "pottery", what: "Pottery: soft shadows, reflected room, depth of field", commands: [] },
  { scene: "magazine", what: "Magazine, open on the table", commands: ["cover=3.14159", "leaf=0,3.14159"] },
  { scene: "nebula", what: "Galaxy of four million particles", commands: ["count=4000000"] },
  { scene: "pool", what: "Water", commands: [] },
  { scene: "atlas", what: "3.7-gigapixel map", commands: ["view=33.5,28.6,3.2"] },
];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function rowOf(value: unknown): Row {
  if (isRecord(value) && typeof value.what === "string" && Array.isArray(value.gpuMs)) {
    const gpuMs = value.gpuMs.filter((ms) => typeof ms === "number");
    if (gpuMs.length === SIZES.length) {
      return { what: value.what, gpuMs };
    }
  }
  throw new Error(`docs/speed.json: each row needs what and gpuMs, one number per size of ${SIZES.join(", ")}`);
}

async function recorded(): Promise<Speed> {
  const value: unknown = await Bun.file(record).json();
  if (!isRecord(value) || typeof value.adapter !== "string" || !Array.isArray(value.rows)) {
    throw new Error("docs/speed.json needs an adapter and rows");
  }
  return { adapter: value.adapter, rows: value.rows.map(rowOf) };
}

export async function speedTable(): Promise<string> {
  const { adapter, rows } = await recorded();
  const cells = rows.map(({ what, gpuMs }) => `| ${what} | ${gpuMs.map((ms) => `${ms.toFixed(2)} ms`).join(" | ")} |`);
  return [`| GPU time per frame, ${adapter} | 1080p | 4K |`, "| --- | ---: | ---: |", ...cells].join("\n");
}

function medians(value: unknown): { adapter: string; gpuMs: number[] } {
  if (!isRecord(value) || typeof value.adapter !== "string" || !Array.isArray(value.runs)) {
    throw new Error("zenith-bench wrote no runs");
  }
  const runs: unknown[] = value.runs;
  const gpuMs = runs.map((run) => {
    if (!isRecord(run) || !isRecord(run.gpuMs) || typeof run.gpuMs.p50 !== "number") {
      throw new Error("zenith-bench wrote a run with no GPU time");
    }
    return run.gpuMs.p50;
  });
  return { adapter: value.adapter.replace(/^\w+ \/ /, ""), gpuMs };
}

async function time({ scene, commands }: Timed, out: string): Promise<{ adapter: string; gpuMs: number[] }> {
  const child = Bun.spawn(
    [
      join(zenith, "target/release/zenith-bench"),
      ...["--scene", scene, "--size", SIZES.join(","), "--seconds", SECONDS, "--pace", "flat", "--out", out],
      ...commands.flatMap((command) => ["--cmd", command]),
    ],
    { cwd: zenith, stdout: "ignore", stderr: "pipe" },
  );
  const said = await new Response(child.stderr).text();
  if ((await child.exited) !== 0) {
    throw new Error(`zenith-bench ${scene} failed:\n${said}`);
  }
  return medians(await Bun.file(out).json());
}

async function main(): Promise<void> {
  const build = Bun.spawn(["cargo", "build", "--release", "-p", "zenith-bench"], { cwd: zenith, stdout: "inherit", stderr: "inherit" });
  if ((await build.exited) !== 0) {
    throw new Error("zenith-bench did not build");
  }
  const scratch = await mkdtemp(join(tmpdir(), "zenith-speed-"));
  const best = TIMED.map(() => SIZES.map(() => Number.POSITIVE_INFINITY));
  let adapter = "";
  try {
    for (let round = 0; round < ROUNDS; round += 1) {
      for (const [index, timed] of TIMED.entries()) {
        const timing = await time(timed, join(scratch, "bench.json"));
        adapter = timing.adapter;
        best[index] = (best[index] ?? []).map((ms, size) => Math.min(ms, timing.gpuMs[size] ?? ms));
      }
    }
  } finally {
    await rm(scratch, { recursive: true });
  }
  const rows = TIMED.map(({ what }, index) => ({ what, gpuMs: (best[index] ?? []).map((ms) => Number(ms.toFixed(2))) }));
  await Bun.write(record, `${JSON.stringify({ adapter, rows }, null, 2)}\n`);
  const table = await speedTable();
  const page = await Bun.file(readme).text();
  await Bun.write(readme, page.replace(/(<!-- speed -->\n)[\s\S]*?(\n<!-- \/speed -->)/, (_, before: string, after: string) => `${before}${table}${after}`));
  await Bun.write(Bun.stdout, `${table}\n`);
}

if (import.meta.main) {
  await main();
}
