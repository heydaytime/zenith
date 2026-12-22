import { mkdirSync } from "node:fs";
import { join, relative, resolve } from "node:path";

import { AssetsError, CACHE, PACKS_FILE, PACK_NAMES, PROBLEMS, type Pack, type PackName, ZENITH, readPacks, sha256 } from "./assets";

const USAGE = `usage: bun tools/pack.ts --out DIR
Packs the Earth assets in assets/cache into the archives tools/bootstrap.ts downloads, and records their sizes and
SHA-256 in assets/packs.json. macOS only: its tar writes archives without owners or extended attributes.`;

async function pack(name: PackName, out: string): Promise<Pack> {
  const problem = await PROBLEMS[name]();
  if (problem !== null) {
    throw new AssetsError(`${name} is not ready to pack: ${problem}`);
  }
  const file = `zenith-${name}.tar`;
  const path = join(out, file);
  const child = Bun.spawn(
    ["tar", "-H", "--no-xattrs", "--no-mac-metadata", "--uid", "0", "--gid", "0", "--uname", "", "--gname", "", "-cf", path, "-C", CACHE, name],
    { env: { ...process.env, COPYFILE_DISABLE: "1" }, stdout: "inherit", stderr: "inherit" },
  );
  if ((await child.exited) !== 0) {
    throw new AssetsError(`packing ${name} failed`);
  }
  return { name, file, bytes: Bun.file(path).size, sha256: await sha256([path]) };
}

async function main(): Promise<void> {
  const [flag, value] = Bun.argv.slice(2);
  if (flag !== "--out" || value === undefined) {
    throw new AssetsError(USAGE);
  }
  const out = resolve(value);
  mkdirSync(out, { recursive: true });
  const { url } = await readPacks();
  const packs = await Promise.all(PACK_NAMES.map((name) => pack(name, out)));
  await Bun.write(PACKS_FILE, `${JSON.stringify({ url, packs }, null, 2)}\n`);
  for (const entry of packs) {
    console.log(`${join(out, entry.file)} ${entry.bytes} bytes`);
  }
  console.log(`recorded in ${relative(ZENITH, PACKS_FILE)}`);
}

try {
  await main();
} catch (error) {
  console.error(`pack: ${error instanceof Error ? error.message : String(error)}`);
  process.exit(1);
}
