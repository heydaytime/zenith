import { brotliCompressSync, constants } from "node:zlib";
import { join, resolve } from "node:path";

const zenith = resolve(import.meta.dir, "..");
export const RATCHET_PATH = join(zenith, "tools/size-ratchet.json");
const RATCHET_MARGIN_BYTES = 2048;
const RATCHET_MARGIN_SHARE = 0.01;
const STD_CRATES = new Set(["core", "alloc", "std", "compiler_builtins"]);

export type CrateSize = { owner: string; functions: number; bytes: number; brotli: number };

export type Attribution = {
  totalBytes: number;
  codeBytes: number;
  dataBytes: number;
  otherBytes: number;
  namedFunctions: number;
  crates: CrateSize[];
};

class Reader {
  offset = 0;
  constructor(readonly bytes: Uint8Array) {}

  byte(): number {
    const value = this.bytes[this.offset];
    if (value === undefined) {
      throw new Error(`wasm ends early at byte ${this.offset}`);
    }
    this.offset += 1;
    return value;
  }

  uleb(): number {
    let result = 0;
    let shift = 0;
    for (;;) {
      const byte = this.byte();
      result += (byte & 0x7f) * 2 ** shift;
      if ((byte & 0x80) === 0) {
        return result;
      }
      shift += 7;
    }
  }

  name(): string {
    const length = this.uleb();
    const text = new TextDecoder().decode(this.bytes.subarray(this.offset, this.offset + length));
    this.offset += length;
    return text;
  }
}

function importedFunctions(section: Uint8Array): number {
  const reader = new Reader(section);
  let functions = 0;
  const count = reader.uleb();
  for (let index = 0; index < count; index += 1) {
    reader.name();
    reader.name();
    const kind = reader.byte();
    switch (kind) {
      case 0:
        functions += 1;
        reader.uleb();
        break;
      case 1:
        reader.byte();
        limits(reader);
        break;
      case 2:
        limits(reader);
        break;
      case 3:
        reader.byte();
        reader.byte();
        break;
      case 4:
        reader.byte();
        reader.uleb();
        break;
      default:
        throw new Error(`unknown import kind ${kind}`);
    }
  }
  return functions;
}

function limits(reader: Reader): void {
  const flags = reader.byte();
  reader.uleb();
  if ((flags & 1) !== 0) {
    reader.uleb();
  }
}

function functionNames(section: Uint8Array): Map<number, string> {
  const reader = new Reader(section);
  const names = new Map<number, string>();
  while (reader.offset < section.length) {
    const id = reader.byte();
    const size = reader.uleb();
    const end = reader.offset + size;
    if (id === 1) {
      const count = reader.uleb();
      for (let index = 0; index < count; index += 1) {
        const func = reader.uleb();
        names.set(func, reader.name());
      }
    }
    reader.offset = end;
  }
  return names;
}

export function owner(name: string | undefined): string {
  if (name === undefined) {
    return "(unnamed)";
  }
  if (name.startsWith("__wbg") || name.startsWith("__wbindgen") || name.startsWith("wasm_bindgen")) {
    return "wasm_bindgen";
  }
  const crates = [...name.matchAll(/(?:^|[^A-Za-z0-9_:])([A-Za-z_][A-Za-z0-9_]*)(?:\[[0-9a-f]+\])?::/g)].map((match) => match[1] ?? "");
  const first = crates[0];
  if (first === undefined) {
    return "(exports and shims)";
  }
  return crates.find((crate) => !STD_CRATES.has(crate)) ?? first;
}

function brotli(bytes: Uint8Array): number {
  return brotliCompressSync(bytes, {
    params: { [constants.BROTLI_PARAM_QUALITY]: 9, [constants.BROTLI_PARAM_SIZE_HINT]: bytes.byteLength },
  }).byteLength;
}

export function attribute(wasm: Uint8Array): Attribution {
  if (wasm[0] !== 0 || wasm[1] !== 0x61 || wasm[2] !== 0x73 || wasm[3] !== 0x6d) {
    throw new Error("not a wasm module");
  }
  const reader = new Reader(wasm);
  reader.offset = 8;
  let imports = 0;
  let code: Uint8Array | null = null;
  let codeStart = 0;
  let names = new Map<number, string>();
  let codeBytes = 0;
  let dataBytes = 0;
  let customBytes = 0;
  while (reader.offset < wasm.length) {
    const id = reader.byte();
    const size = reader.uleb();
    const start = reader.offset;
    const body = wasm.subarray(start, start + size);
    if (id === 2) {
      imports = importedFunctions(body);
    } else if (id === 10) {
      code = body;
      codeStart = start;
      codeBytes = size;
    } else if (id === 11) {
      dataBytes = size;
    } else if (id === 0) {
      customBytes += size;
      const custom = new Reader(body);
      if (custom.name() === "name") {
        names = functionNames(body.subarray(custom.offset));
      }
    }
    reader.offset = start + size;
  }
  if (code === null) {
    throw new Error("the wasm has no code section");
  }
  if (names.size === 0) {
    throw new Error("the wasm has no function names; attribute the named copy, not the stripped one");
  }
  const bodies = new Map<string, Uint8Array[]>();
  const counts = new Map<string, number>();
  const sections = new Reader(code);
  const count = sections.uleb();
  for (let index = 0; index < count; index += 1) {
    const size = sections.uleb();
    const body = wasm.subarray(codeStart + sections.offset, codeStart + sections.offset + size);
    sections.offset += size;
    const key = owner(names.get(imports + index));
    const list = bodies.get(key) ?? [];
    list.push(body);
    bodies.set(key, list);
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const crates = [...bodies.entries()]
    .map(([key, parts]): CrateSize => {
      const joined = new Uint8Array(parts.reduce((sum, part) => sum + part.byteLength, 0));
      let offset = 0;
      for (const part of parts) {
        joined.set(part, offset);
        offset += part.byteLength;
      }
      return { owner: key, functions: counts.get(key) ?? 0, bytes: joined.byteLength, brotli: brotli(joined) };
    })
    .sort((a, b) => b.bytes - a.bytes);
  return {
    totalBytes: wasm.byteLength - customBytes,
    codeBytes,
    dataBytes,
    otherBytes: wasm.byteLength - 8 - codeBytes - dataBytes - customBytes,
    namedFunctions: names.size,
    crates,
  };
}

function kib(bytes: number): string {
  return `${(bytes / 1024).toFixed(1)} KiB`;
}

export function formatAttribution(attribution: Attribution, limit: number): string {
  const lines = [`${"owner".padEnd(26)} ${"functions".padStart(9)} ${"raw".padStart(11)} ${"share".padStart(6)} ${"brotli alone".padStart(13)}`];
  const shown = attribution.crates.slice(0, limit);
  const rest = attribution.crates.slice(limit);
  const row = (name: string, functions: number, bytes: number, compressed: number): string =>
    `${name.padEnd(26)} ${String(functions).padStart(9)} ${kib(bytes).padStart(11)} ${`${((bytes / attribution.totalBytes) * 100).toFixed(1)}%`.padStart(6)} ${kib(compressed).padStart(13)}`;
  for (const crate of shown) {
    lines.push(row(crate.owner, crate.functions, crate.bytes, crate.brotli));
  }
  if (rest.length > 0) {
    lines.push(
      row(
        `(${rest.length} more)`,
        rest.reduce((sum, crate) => sum + crate.functions, 0),
        rest.reduce((sum, crate) => sum + crate.bytes, 0),
        rest.reduce((sum, crate) => sum + crate.brotli, 0),
      ),
    );
  }
  lines.push(`${"data section".padEnd(26)} ${"".padStart(9)} ${kib(attribution.dataBytes).padStart(11)}`);
  lines.push(`${"other sections".padEnd(26)} ${"".padStart(9)} ${kib(attribution.otherBytes).padStart(11)}`);
  return lines.join("\n");
}

export type Ratchet = Record<string, { brotliBytes: number }>;

export function ratchetKey(features: string[] | null): string {
  return features === null ? "default" : [...features].sort().join(",");
}

export async function readRatchet(): Promise<Ratchet> {
  const file = Bun.file(RATCHET_PATH);
  if (!(await file.exists())) {
    return {};
  }
  const parsed: unknown = await file.json();
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    throw new Error(`${RATCHET_PATH} must be an object keyed by feature set`);
  }
  const ratchet: Ratchet = {};
  const entries: [string, unknown][] = Object.entries(parsed);
  for (const [key, value] of entries) {
    const bytes: unknown = typeof value === "object" && value !== null && "brotliBytes" in value ? value.brotliBytes : null;
    if (typeof bytes !== "number") {
      throw new Error(`${RATCHET_PATH} entry ${key} needs a numeric brotliBytes`);
    }
    ratchet[key] = { brotliBytes: bytes };
  }
  return ratchet;
}

export async function writeRatchet(key: string, shipped: number): Promise<number> {
  const ratchet = await readRatchet();
  const limit = Math.ceil(shipped + Math.max(RATCHET_MARGIN_BYTES, shipped * RATCHET_MARGIN_SHARE));
  ratchet[key] = { brotliBytes: limit };
  const sorted = Object.fromEntries(Object.entries(ratchet).sort(([a], [b]) => a.localeCompare(b)));
  await Bun.write(RATCHET_PATH, `${JSON.stringify(sorted, null, 2)}\n`);
  return limit;
}

if (import.meta.main) {
  const [path, limit = "24"] = Bun.argv.slice(2);
  if (path === undefined) {
    await Bun.write(Bun.stderr, "usage: bun tools/size.ts <named.wasm> [rows]\n");
    process.exit(1);
  }
  const attribution = attribute(new Uint8Array(await Bun.file(path).arrayBuffer()));
  await Bun.write(Bun.stdout, `${formatAttribution(attribution, Number(limit))}\n`);
}
