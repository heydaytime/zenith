import { lstatSync, readdirSync } from "node:fs";
import { join, relative, resolve } from "node:path";

export const ZENITH = resolve(import.meta.dir, "..");
export const CACHE = join(ZENITH, "assets", "cache");
export const PACKS_FILE = join(ZENITH, "assets", "packs.json");

const TILES_SHA256 = "1aa87901cd91263195bf5d8dcdd42ee9813286627b2b78401ad9d752dac83d88";
const TILES = 6120;
const PAGES_SHA256 = "39bea515b2d9075e965f07378f962aa4615f2936ab97c86cc9e86ff1f60400bd";
const PAGES = 48;
const EARTH: ReadonlyArray<readonly [string, string]> = [
  ["day-8k.jpg", "9efae7bb4744a75c60f62af0e83597c6fc5b6d3035e4bd6b5d20d61c3da153bf"],
  ["day-2k.jpg", "4c6c9f36ce7668518e57196544c837c07591e42598ca1f424e31023e16f5e89b"],
  ["night-8k.jpg", "3a90de943eae38b1dba265a83b66a1b22c3c9ad2527c2e210bcd8389a9a9035b"],
  ["night-2k.jpg", "38ccef20745ebcee92ed7304a816aea306346ff1999ed7419adb666320762ecd"],
  ["clouds-8k.jpg", "90ccacb970bf21e74a0b0ef3567db40e7dab99be1e13c202669a60020b8a213b"],
  ["clouds-2k.jpg", "9e439e5eb19bc302f03c52b46ca0f07f68f25f49ec0d042f02d1af7ada86e68e"],
  ["surface-8k.png", "63f1af40987ba68cc8064d33392586a21d0e9664e30e7dee9da24f3e138bde94"],
  ["surface-2k.png", "6377b8b0a6f79f01fa1c5f60d07796af154d4cbfef9b05b1d6af99a14cf55312"],
  ["bathymetry-8k.png", "99ec6161341a2970213de99aad2ee3c2ab49d79e26ef451ff3a666752be00508"],
  ["bathymetry-2k.png", "000319a6340ff698fe26163308a12f19575c6d971495b86daab07fb19b8ec447"],
];

export type Pack = { name: string; file: string; bytes: number; sha256: string };

export type Packs = { url: string; packs: Pack[] };

export const PACK_NAMES = ["earth", "earth-tiles", "earth-ktx2"] as const;

export type PackName = (typeof PACK_NAMES)[number];

export class AssetsError extends Error {}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function pack(value: unknown): Pack {
  if (
    !isRecord(value) ||
    typeof value["name"] !== "string" ||
    typeof value["file"] !== "string" ||
    typeof value["bytes"] !== "number" ||
    typeof value["sha256"] !== "string"
  ) {
    throw new AssetsError(`${relative(ZENITH, PACKS_FILE)} holds a pack without a name, file, bytes and sha256`);
  }
  return { name: value["name"], file: value["file"], bytes: value["bytes"], sha256: value["sha256"] };
}

export async function readPacks(): Promise<Packs> {
  const data: unknown = await Bun.file(PACKS_FILE).json();
  if (!isRecord(data) || typeof data["url"] !== "string" || !Array.isArray(data["packs"])) {
    throw new AssetsError(`${relative(ZENITH, PACKS_FILE)} needs a url and a list of packs`);
  }
  return { url: data["url"], packs: data["packs"].map(pack) };
}

export function exists(path: string): boolean {
  return lstatSync(path, { throwIfNoEntry: false }) !== undefined;
}

export async function sha256(paths: ReadonlyArray<string>): Promise<string> {
  const hasher = new Bun.CryptoHasher("sha256");
  for (const path of paths) {
    for await (const chunk of Bun.file(path).stream()) {
      hasher.update(chunk);
    }
  }
  return hasher.digest("hex");
}

export async function mismatch(paths: ReadonlyArray<string>, expected: string): Promise<string | null> {
  const missing = paths.find((path) => !exists(path));
  if (missing !== undefined) {
    return `${relative(ZENITH, missing)} is missing`;
  }
  const actual = await sha256(paths);
  return actual === expected ? null : `SHA-256 is ${actual}, expected ${expected}`;
}

function files(directory: string, extension: string): string[] {
  if (!exists(directory)) {
    return [];
  }
  return readdirSync(directory, { recursive: true, encoding: "utf8" })
    .filter((name) => name.endsWith(extension))
    .map((name) => join(directory, name))
    .sort();
}

export async function tilesProblem(): Promise<string | null> {
  const root = join(CACHE, "earth-tiles");
  const level = Array.from({ length: 12 * 24 }, (_, index) => join(root, "21600", `${Math.floor(index / 24)}-${index % 24}.webp`));
  const problem = await mismatch(level, TILES_SHA256);
  if (problem !== null) {
    return problem;
  }
  const found = ["10800", "21600", "43200", "86400"].reduce((sum, width) => sum + files(join(root, width), ".webp").length, 0);
  return found === TILES ? null : `found ${found} tiles, expected ${TILES}`;
}

export async function earthProblem(): Promise<string | null> {
  for (const [file, expected] of EARTH) {
    const problem = await mismatch([join(CACHE, "earth", file)], expected);
    if (problem !== null) {
      return `${file}: ${problem}`;
    }
  }
  return exists(join(CACHE, "earth", "manifest.json")) ? null : "manifest.json is missing";
}

export async function pagesProblem(): Promise<string | null> {
  const pages = files(join(CACHE, "earth-ktx2"), ".ktx2");
  return pages.length === PAGES ? mismatch(pages, PAGES_SHA256) : `found ${pages.length} KTX2 pages, expected ${PAGES}`;
}

export const PROBLEMS: Record<PackName, () => Promise<string | null>> = {
  earth: earthProblem,
  "earth-tiles": tilesProblem,
  "earth-ktx2": pagesProblem,
};
