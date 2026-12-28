import { chmodSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { basename, delimiter, dirname, join, relative, resolve } from "node:path";

import { AssetsError, CACHE, type PackName, type Packs, PROBLEMS, ZENITH, exists, mismatch, readPacks } from "./assets";

const TOOLS = join(ZENITH, ".tools");
const BAKE = join(ZENITH, "bake");
const WASM_TARGET = "wasm32-unknown-unknown";
const EXE = process.platform === "win32" ? ".exe" : "";
const HOST = `${process.platform}-${process.arch}`;

const USAGE = `usage: bun tools/bootstrap.ts [--tools | --planet] [--tiles DIR] [--from DIR|URL] [--bake]
Prepares everything git ignores. Safe to rerun: it checks what is there and fetches only what is missing.
  --tools       only the WebAssembly tools, for scenes that need no assets (pool, pottery, nebula, lab, magazine, library, diorama)
  --planet      only the maps and tiles for the native planet
  --tiles DIR   link an Earth tile pyramid already on this machine instead of downloading one
  --from WHERE  fetch the asset packs from a folder or another URL
  --bake        rebuild the Earth maps and compressed pages from their public sources (macOS)`;

type Archive = { archive: string; sha256: string };

type Tool = { name: string; version: string; url: string; hosts: Record<string, Archive>; folder: (archive: string) => string };

const WASM_BINDGEN: Tool = {
  name: "wasm-bindgen",
  version: "0.2.130",
  url: "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130",
  hosts: {
    "darwin-arm64": { archive: "wasm-bindgen-0.2.130-aarch64-apple-darwin.tar.gz", sha256: "b90ddb9357f584b1af897d58ad77e4cce2b48fc17e2a967bc249a87f72809444" },
    "darwin-x64": { archive: "wasm-bindgen-0.2.130-x86_64-apple-darwin.tar.gz", sha256: "eb209c115b7cb95832423c1aa3f4d06d6c53f63ef74fc4b6fb79ef0b2eea5f10" },
    "linux-arm64": { archive: "wasm-bindgen-0.2.130-aarch64-unknown-linux-gnu.tar.gz", sha256: "cc8dd8e90aa9111758168d30c63a14b7f0276997d9d60d3e160a1fb5e7d3b919" },
    "linux-x64": { archive: "wasm-bindgen-0.2.130-x86_64-unknown-linux-musl.tar.gz", sha256: "9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f" },
    "win32-x64": { archive: "wasm-bindgen-0.2.130-x86_64-pc-windows-msvc.tar.gz", sha256: "844d23f1b56097549b936dd2e0d561fadebc1e8c9e985d5068b6b919654104ad" },
  },
  folder: (archive) => archive.replace(/\.tar\.gz$/, ""),
};

const WASM_OPT: Tool = {
  name: "wasm-opt",
  version: "134",
  url: "https://github.com/WebAssembly/binaryen/releases/download/version_134.a",
  hosts: {
    "darwin-arm64": { archive: "binaryen-version_134.a-arm64-macos.tar.gz", sha256: "59b85a599916ea2956cf2cd83d7daf26911b3aa695c2102bb1daf39b818d732c" },
    "darwin-x64": { archive: "binaryen-version_134.a-x86_64-macos.tar.gz", sha256: "d79456af91d338282f04bce729445c84da569442b91fb1f0eab2c94175ed99ac" },
    "linux-arm64": { archive: "binaryen-version_134.a-aarch64-linux.tar.gz", sha256: "9dee1c7735f4aaff2a18bd62b6087147f49dff66e709de436ffa7560a208c4df" },
    "linux-x64": { archive: "binaryen-version_134.a-x86_64-linux.tar.gz", sha256: "1d36402f83ccef82f7d53ed5cc4a1f55b73b4e9e141e469397cdcdc33d46f6dd" },
    "win32-x64": { archive: "binaryen-version_134.a-x86_64-windows.tar.gz", sha256: "ef0abc38c2ff255e767709ee8796597bfb728f3eb5715eed9041b6398ac7ed16" },
  },
  folder: () => join("binaryen-version_134.a", "bin"),
};

const ASTCENC = {
  url: "https://github.com/ARM-software/astc-encoder/releases/download/5.7.1/astcenc-5.7.1-macos-universal.zip",
  archive: "cb2dd75e33fcc12ebaae9e2230649e30da10c152b029a6d2f3440f6d45ed5c45",
  binary: "f0dacc8e079bbfeaa5c807783e8c46269e14e3cee398096b5d4ba64229e024a0",
};

const FILES: ReadonlyArray<{ path: string; url: string; sha256: string }> = [
  {
    path: "hdri/belfast_sunset_puresky_2k.hdr",
    url: "https://dl.polyhaven.org/file/ph-assets/HDRIs/hdr/2k/belfast_sunset_puresky_2k.hdr",
    sha256: "273003109ca1cfb798ce6b96e09ac8440f763d0ef0c376bbe77492613540b4a3",
  },
  {
    path: "models/DamagedHelmet.glb",
    url: "https://raw.githubusercontent.com/KhronosGroup/glTF-Sample-Assets/5bad5aaa0bbb5d0f9cdc934e626f27d0df1e79b8/Models/DamagedHelmet/glTF-Binary/DamagedHelmet.glb",
    sha256: "a1e3b04de97b11de564ce6e53b95f02954a297f0008183ac63a4f5974f6b32d8",
  },
];

type Options = { toolsOnly: boolean; planet: boolean; tiles: string | null; from: string | null; bake: boolean };

type Step = { name: string; problem: () => Promise<string | null>; prepare: () => Promise<void> };

function parse(argv: string[]): Options {
  const options: Options = { toolsOnly: false, planet: false, tiles: null, from: null, bake: false };
  const rest = [...argv];
  while (rest.length > 0) {
    const flag = rest.shift();
    if (flag === "--tools") {
      options.toolsOnly = true;
    } else if (flag === "--planet") {
      options.planet = true;
    } else if (flag === "--bake") {
      options.bake = true;
    } else if (flag === "--tiles" || flag === "--from") {
      const value = rest.shift();
      if (value === undefined) {
        throw new AssetsError(`${flag} needs a value\n${USAGE}`);
      }
      if (flag === "--tiles") {
        options.tiles = resolve(value);
      } else {
        options.from = value;
      }
    } else {
      throw new AssetsError(`unknown flag ${flag}\n${USAGE}`);
    }
  }
  if (options.planet && (options.toolsOnly || options.bake)) {
    throw new AssetsError(`--planet cannot be combined with --tools or --bake\n${USAGE}`);
  }
  return options;
}

const environment = {
  ...process.env,
  PATH: [join(homedir(), ".cargo", "bin"), process.env["PATH"] ?? ""].join(delimiter),
};

async function run(command: ReadonlyArray<string>, cwd: string): Promise<void> {
  const child = Bun.spawn([...command], { cwd, env: environment, stdout: "inherit", stderr: "inherit" });
  const code = await child.exited;
  if (code !== 0) {
    throw new AssetsError(`\`${command.join(" ")}\` in ${relative(ZENITH, cwd) || "."} exited with ${code}`);
  }
}

async function output(command: ReadonlyArray<string>): Promise<string> {
  const child = Bun.spawn([...command], { cwd: ZENITH, env: environment, stdout: "pipe", stderr: "inherit" });
  const [text, code] = await Promise.all([new Response(child.stdout).text(), child.exited]);
  if (code !== 0) {
    throw new AssetsError(`\`${command.join(" ")}\` exited with ${code}`);
  }
  return text;
}

async function fetched(url: string, expected: string, path: string): Promise<void> {
  const response = await fetch(url);
  if (!response.ok) {
    throw new AssetsError(`GET ${url} answered ${response.status}`);
  }
  await Bun.write(path, response);
  const problem = await mismatch([path], expected);
  if (problem !== null) {
    rmSync(path, { force: true });
    throw new AssetsError(`${url}: ${problem}`);
  }
}

async function scratch(use: (work: string) => Promise<void>): Promise<void> {
  const work = mkdtempSync(join(tmpdir(), "zenith-"));
  try {
    await use(work);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

async function unpack(archive: string, into: string): Promise<void> {
  mkdirSync(into, { recursive: true });
  await run(["tar", "-xf", archive, "-C", into], ZENITH);
}

async function lockedVersion(crate: string): Promise<string> {
  const lock = (await Bun.file(join(ZENITH, "Cargo.lock")).text()).replaceAll("\r\n", "\n");
  const version = new RegExp(`name = "${crate}"\\nversion = "([^"]+)"`).exec(lock)?.[1];
  if (version === undefined) {
    throw new AssetsError(`Cargo.lock does not pin ${crate}`);
  }
  return version;
}

function hosted(tool: Tool): Step {
  const pinned = tool.hosts[HOST];
  if (pinned === undefined) {
    throw new AssetsError(`${tool.name} ${tool.version} has no build for ${HOST}; it has ${Object.keys(tool.hosts).join(", ")}`);
  }
  const binary = join(TOOLS, "bin", `${tool.name}${EXE}`);
  const stamp = join(TOOLS, `${tool.name}.sha256`);
  return {
    name: `${tool.name} ${tool.version}`,
    problem: async () => {
      if (!existsSync(binary) || !existsSync(stamp)) {
        return "not installed";
      }
      return (await Bun.file(stamp).text()) === pinned.sha256 ? null : "another build is installed";
    },
    prepare: () =>
      scratch(async (work) => {
        const archive = join(work, pinned.archive);
        await fetched(`${tool.url}/${pinned.archive}`, pinned.sha256, archive);
        await unpack(archive, work);
        const folder = join(work, tool.folder(pinned.archive));
        mkdirSync(dirname(binary), { recursive: true });
        cpSync(join(folder, basename(binary)), binary);
        chmodSync(binary, 0o755);
        const libraries = join(dirname(folder), "lib");
        for (const name of existsSync(libraries) ? readdirSync(libraries) : []) {
          if (/\.(?:dylib|so[.\d]*|dll)$/.test(name)) {
            cpSync(join(libraries, name), join(TOOLS, "lib", name));
          }
        }
        await Bun.write(stamp, pinned.sha256);
      }),
  };
}

function toolSteps(): Step[] {
  return [
    {
      name: `${WASM_TARGET} target`,
      problem: async () =>
        (await output(["rustup", "target", "list", "--installed"])).split(/\r?\n/).includes(WASM_TARGET) ? null : "not installed",
      prepare: () => run(["rustup", "target", "add", WASM_TARGET], ZENITH),
    },
    hosted(WASM_BINDGEN),
    hosted(WASM_OPT),
  ];
}

function packStep(name: PackName, packs: Packs, from: string | null): Step {
  const pack = packs.packs.find((entry) => entry.name === name);
  if (pack === undefined) {
    throw new AssetsError(`packs.json has no ${name} pack`);
  }
  const folder = join(CACHE, name);
  return {
    name: `${name} (${Math.round(pack.bytes / 1e6)} MB)`,
    problem: PROBLEMS[name],
    prepare: () =>
      scratch(async (work) => {
        const local = from !== null && !/^https?:/.test(from);
        const archive = local ? join(resolve(from), pack.file) : join(work, pack.file);
        if (local) {
          const problem = await mismatch([archive], pack.sha256);
          if (problem !== null) {
            throw new AssetsError(`${archive}: ${problem}`);
          }
        } else {
          await fetched(`${from ?? packs.url}/${pack.file}`, pack.sha256, archive);
        }
        rmSync(folder, { recursive: true, force: true });
        await unpack(archive, CACHE);
      }),
  };
}

function linkStep(tiles: string): Step {
  const link = join(CACHE, "earth-tiles");
  return {
    name: "earth-tiles link",
    problem: PROBLEMS["earth-tiles"],
    prepare: async () => {
      if (exists(link) && !lstatSync(link).isSymbolicLink()) {
        throw new AssetsError(`${relative(ZENITH, link)} exists and is not a link; move it aside`);
      }
      rmSync(link, { force: true });
      mkdirSync(CACHE, { recursive: true });
      symlinkSync(tiles, link, "junction");
    },
  };
}

function bakeSteps(): Step[] {
  const astcenc = join(TOOLS, "bin", "astcenc");
  return [
    { name: "earth maps", problem: PROBLEMS.earth, prepare: () => run(["cargo", "run", "--release"], BAKE) },
    {
      name: "astcenc 5.7.1",
      problem: () => mismatch([astcenc], ASTCENC.binary),
      prepare: () =>
        scratch(async (work) => {
          if (process.platform !== "darwin") {
            throw new AssetsError("--bake compresses pages with the macOS astcenc; run it on a Mac");
          }
          const zip = join(work, basename(ASTCENC.url));
          await fetched(ASTCENC.url, ASTCENC.archive, zip);
          await unpack(zip, work);
          mkdirSync(dirname(astcenc), { recursive: true });
          cpSync(join(work, "bin", "astcenc"), astcenc);
          chmodSync(astcenc, 0o755);
        }),
    },
    { name: "compressed pages", problem: PROBLEMS["earth-ktx2"], prepare: () => run(["cargo", "run", "--release", "--", "pages"], BAKE) },
  ];
}

async function assetSteps(options: Options): Promise<Step[]> {
  const packs = await readPacks();
  const tiles = options.tiles === null ? packStep("earth-tiles", packs, options.from) : linkStep(options.tiles);
  if (options.planet) {
    return [tiles, packStep("earth", packs, options.from)];
  }
  return [
    tiles,
    ...(options.bake ? bakeSteps() : [packStep("earth", packs, options.from), packStep("earth-ktx2", packs, options.from)]),
    ...FILES.map((file): Step => {
      const path = join(CACHE, file.path);
      return {
        name: file.path,
        problem: () => mismatch([path], file.sha256),
        prepare: async () => {
          mkdirSync(dirname(path), { recursive: true });
          await fetched(file.url, file.sha256, path);
        },
      };
    }),
  ];
}

async function settle(step: Step): Promise<void> {
  const before = await step.problem();
  if (before !== null) {
    console.log(`fetching  ${step.name}: ${before}`);
    await step.prepare();
    const after = await step.problem();
    if (after !== null) {
      throw new AssetsError(`${step.name} is still not ready: ${after}`);
    }
  }
  console.log(`ready     ${step.name}`);
}

async function main(): Promise<void> {
  const options = parse(Bun.argv.slice(2));
  const locked = await lockedVersion("wasm-bindgen");
  if (locked !== WASM_BINDGEN.version) {
    throw new AssetsError(`Cargo.lock pins wasm-bindgen ${locked}, tools/bootstrap.ts ${WASM_BINDGEN.version}; pin the release Cargo.lock names`);
  }
  const steps = [...(options.planet ? [] : toolSteps()), ...(options.toolsOnly ? [] : await assetSteps(options))];
  if (options.bake) {
    for (const step of steps) {
      await settle(step);
    }
  } else {
    await Promise.all(steps.map(settle));
  }
  console.log("Zenith is ready");
}

try {
  await main();
} catch (error) {
  console.error(`bootstrap: ${error instanceof Error ? error.message : String(error)}`);
  process.exit(1);
}
