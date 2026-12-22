import { Glob } from "bun";
import { existsSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { speedTable } from "./speed";

const zenith = resolve(import.meta.dir, "..");
const SKIPPED = /(^|\/)(node_modules|target|reports|\.tools|dist[^/]*)\//;
const SPEED = /<!-- speed -->\n([\s\S]*?)\n<!-- \/speed -->/;

export type Read = (path: string) => string | null;
type Fence = { line: number; info: string; body: string };

function fences(source: string): Fence[] {
  const found: Fence[] = [];
  let open: { line: number; info: string; body: string[] } | null = null;
  for (const [index, line] of source.split("\n").entries()) {
    const mark = /^```(.*)$/.exec(line);
    if (mark === null) {
      open?.body.push(line);
    } else if (open === null) {
      open = { line: index + 1, info: mark[1] ?? "", body: [] };
    } else {
      found.push({ line: open.line, info: open.info, body: open.body.join("\n") });
      open = null;
    }
  }
  return found;
}

function flush(text: string): string {
  const lines = text.split("\n");
  const indents = lines.filter((line) => line.trim() !== "").map((line) => line.length - line.trimStart().length);
  const least = Math.min(...indents);
  return lines.map((line) => line.slice(least).trimEnd()).join("\n").trim();
}

function quotes(source: string, excerpt: string): boolean {
  const wanted = flush(excerpt).split("\n");
  const lines = source.split("\n");
  return lines.some((_, start) => flush(lines.slice(start, start + wanted.length).join("\n")) === wanted.join("\n"));
}

function anchors(markdown: string): Set<string> {
  const headings = markdown.replaceAll(/^```[\s\S]*?^```/gm, "").matchAll(/^#{1,6} +(.+)$/gm);
  return new Set(
    [...headings].map((heading) =>
      (heading[1] ?? "")
        .replaceAll(/\[([^\]]*)\]\([^)]*\)/g, "$1")
        .toLowerCase()
        .replaceAll(/[^\p{L}\p{N}\s_-]/gu, "")
        .trim()
        .replaceAll(/\s/g, "-"),
    ),
  );
}

function linkProblem(path: string, source: string, target: string, read: Read, exists: (path: string) => boolean): string | null {
  if (/^(https?:|mailto:)/.test(target)) {
    return null;
  }
  const [file = "", anchor] = target.split("#");
  const linked = file === "" ? path : join(dirname(path), file);
  if (linked.startsWith("..")) {
    return `${target} leaves the repository`;
  }
  if (!exists(linked)) {
    return `${target} does not exist`;
  }
  const text = file === "" ? source : linked.endsWith(".md") ? read(linked) : null;
  return anchor !== undefined && text !== null && !anchors(text).has(anchor) ? `${target} names no heading` : null;
}

export function problems(path: string, source: string, read: Read, exists: (path: string) => boolean): string[] {
  const found: string[] = [];
  for (const fence of fences(source)) {
    const file = /(?:^|\s)file=(\S+)/.exec(fence.info)?.[1];
    const quoted = file === undefined ? null : read(file);
    if (file !== undefined && (quoted === null || !quotes(quoted, fence.body))) {
      found.push(`${path}:${fence.line}: this example is no longer in ${file}; copy it from there again`);
    }
  }
  const prose = source.replaceAll(/^```[\s\S]*?^```/gm, (fence) => fence.replaceAll(/[^\n]/g, ""));
  for (const [index, line] of prose.split("\n").entries()) {
    const targets = [...line.matchAll(/\]\(([^)\s]+)\)/g), ...line.matchAll(/(?:src|href|srcset)="([^"]+)"/g)];
    for (const target of targets) {
      const problem = linkProblem(path, source, target[1] ?? "", read, exists);
      if (problem !== null) {
        found.push(`${path}:${index + 1}: ${problem}`);
      }
    }
  }
  return found;
}

async function main(): Promise<number> {
  const paths = [...new Glob("**/*.md").scanSync({ cwd: zenith, dot: true })].filter((path) => !SKIPPED.test(path)).sort();
  const sources = new Map(await Promise.all(paths.map(async (path): Promise<[string, string]> => [path, await Bun.file(join(zenith, path)).text()])));
  const quoted = new Map<string, string>();
  for (const source of sources.values()) {
    for (const file of source.matchAll(/^```\S+ file=(\S+)/gm)) {
      const path = file[1] ?? "";
      if (existsSync(join(zenith, path))) {
        quoted.set(path, await Bun.file(join(zenith, path)).text());
      }
    }
  }
  const read: Read = (path) => sources.get(path) ?? quoted.get(path) ?? null;
  const exists = (path: string): boolean => existsSync(join(zenith, path));
  const found = [...sources].flatMap(([path, source]) => problems(path, source, read, exists));
  const table = SPEED.exec(sources.get("README.md") ?? "")?.[1];
  if (table !== (await speedTable())) {
    found.push("README.md: the speed table differs from docs/speed.json; run `bun tools/speed.ts`");
  }
  for (const problem of found) {
    await Bun.write(Bun.stderr, `${problem}\n`);
  }
  if (found.length === 0) {
    await Bun.write(Bun.stdout, `docs: every link, picture, example and speed in ${paths.length} pages holds (${relative(process.cwd(), zenith) || "."})\n`);
  }
  return found.length === 0 ? 0 : 1;
}

if (import.meta.main) {
  process.exit(await main());
}
