import { constants as fileModes } from "node:fs";
import { brotliCompressSync, constants, gzipSync } from "node:zlib";
import { cp, mkdir, rm } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, join, resolve } from "node:path";

import { CACHE, PACK_NAMES, PROBLEMS } from "./assets";
import { RATCHET_PATH, attribute, formatAttribution, ratchetKey, readRatchet, writeRatchet } from "./size";

const zenith = resolve(import.meta.dir, "..");
const BROTLI_BUDGET_BYTES = 1.5 * 1024 * 1024;
const ATTRIBUTION_ROWS = 14;
const WASM_FEATURES = [
  "--enable-bulk-memory",
  "--enable-nontrapping-float-to-int",
  "--enable-sign-ext",
  "--enable-mutable-globals",
  "--enable-reference-types",
  "--enable-multivalue",
];
const SITE_FEATURES = ["atlas", "diorama", "library", "magazine", "nebula", "planet", "pool", "pottery"];
const DEMO: Target = {
  out: "dist",
  entries: ["main", "bench", "check", "atlas", "stage", "magazine", "quality", "shoot"].map((name) => `demo/${name}.ts`),
  pages: [
    ...["index", "bench", "check", "atlas", "stage", "magazine", "quality", "shoot"].map((name) => `demo/${name}.html`),
    ...["demo.css", "bench.css", "probe.png", "reels.json", "sequences.json"].map((name) => `demo/${name}`),
  ],
  standsAlone: false,
};
const SITE: Target = {
  out: "dist-site",
  entries: ["site/main.ts", "demo/bench.ts"],
  pages: ["site/index.html", "site/site.css", "demo/bench.html", "demo/demo.css", "demo/bench.css", "demo/sequences.json"],
  standsAlone: true,
};
const OPT_LEVELS = new Set(["0", "1", "2", "3", "s", "z"]);
const WASM_OPT_LEVELS = new Set(["O0", "O1", "O2", "O3", "O4", "Os", "Oz"]);
const SHIPPING_OPT_LEVEL = "3";
const SHIPPING_WASM_OPT = "O3";

const OWN_CRATE: Target = { out: "dist-own", entries: [], pages: [], standsAlone: false };

type Target = { out: string; entries: string[]; pages: string[]; standsAlone: boolean };

type Options = {
  target: Target;
  manifest: string | null;
  features: string[] | null;
  targetDir: string;
  outDir: string;
  optLevel: string;
  wasmOpt: string;
  updateRatchet: boolean;
};

class UsageError extends Error {}

const USAGE =
  "usage: bun tools/build.ts [--site | --manifest YOUR/Cargo.toml] [--features a,b] [--target-dir DIR] [--out DIR] [--opt-level 3|s|z|0-2] [--wasm-opt O3|Os|Oz|O0-O4] [--update-ratchet]";

function parseOptions(argv: string[]): Options {
  const site = argv.includes("--site");
  const target = site ? SITE : argv.includes("--manifest") ? OWN_CRATE : DEMO;
  const options: Options = {
    target,
    manifest: null,
    features: site ? SITE_FEATURES : null,
    targetDir: join(zenith, "target"),
    outDir: join(zenith, target.out),
    optLevel: SHIPPING_OPT_LEVEL,
    wasmOpt: SHIPPING_WASM_OPT,
    updateRatchet: false,
  };
  for (let index = 0; index < argv.length; index += 2) {
    const flag = argv[index];
    if (flag === "--update-ratchet" || flag === "--site") {
      options.updateRatchet ||= flag === "--update-ratchet";
      index -= 1;
      continue;
    }
    const value = argv[index + 1];
    if (value === undefined) {
      throw new UsageError(`${flag} needs a value`);
    }
    switch (flag) {
      case "--features":
        options.features = value.split(",").filter((feature) => feature.length > 0);
        break;
      case "--manifest":
        options.manifest = resolve(value);
        break;
      case "--target-dir":
        options.targetDir = resolve(value);
        break;
      case "--out":
        options.outDir = resolve(value);
        break;
      case "--opt-level":
        if (!OPT_LEVELS.has(value)) {
          throw new UsageError(`--opt-level must be one of ${[...OPT_LEVELS].join(", ")}`);
        }
        options.optLevel = value;
        break;
      case "--wasm-opt":
        if (!WASM_OPT_LEVELS.has(value)) {
          throw new UsageError(`--wasm-opt must be one of ${[...WASM_OPT_LEVELS].join(", ")}`);
        }
        options.wasmOpt = value;
        break;
      default:
        throw new UsageError(`unknown flag ${flag}`);
    }
  }
  return options;
}

async function run(command: string[], cwd: string, env: Record<string, string> = {}): Promise<void> {
  const child = Bun.spawn(command, { cwd, stdout: "inherit", stderr: "inherit", env: { ...process.env, ...env } });
  const code = await child.exited;
  if (code !== 0) {
    throw new Error(`${command.join(" ")} exited with ${code}`);
  }
}

function kib(bytes: number): string {
  return `${(bytes / 1024).toFixed(1)} KiB`;
}

type Sizes = { raw: number; gzip: number; brotli: number };

function measure(bytes: Uint8Array): Sizes {
  return {
    raw: bytes.byteLength,
    gzip: gzipSync(bytes, { level: 9 }).byteLength,
    brotli: brotliCompressSync(bytes, {
      params: {
        [constants.BROTLI_PARAM_QUALITY]: 11,
        [constants.BROTLI_PARAM_SIZE_HINT]: bytes.byteLength,
      },
    }).byteLength,
  };
}

async function sizes(path: string): Promise<Sizes> {
  return measure(new Uint8Array(await Bun.file(path).arrayBuffer()));
}

async function copyEarth(outDir: string): Promise<void> {
  for (const name of PACK_NAMES) {
    const problem = await PROBLEMS[name]();
    if (problem !== null) {
      throw new Error(`the site holds its own pictures of the Earth, and ${problem}; run bun tools/bootstrap.ts`);
    }
    await cp(join(CACHE, name), join(outDir, "assets", "cache", name), {
      recursive: true,
      dereference: true,
      mode: fileModes.COPYFILE_FICLONE,
    });
  }
}

const manifestShape = (value: unknown): value is { package: { name: string } } =>
  typeof value === "object" &&
  value !== null &&
  "package" in value &&
  typeof value.package === "object" &&
  value.package !== null &&
  "name" in value.package &&
  typeof value.package.name === "string";

async function libraryName(manifest: string): Promise<string> {
  const parsed: unknown = Bun.TOML.parse(await Bun.file(manifest).text());
  if (!manifestShape(parsed)) {
    throw new UsageError(`${manifest} names no package`);
  }
  return parsed.package.name.replaceAll("-", "_");
}

async function checkPages(outDir: string, pkg: string): Promise<void> {
  const config = join(outDir, "tsconfig.pages.json");
  await Bun.write(
    config,
    JSON.stringify({
      extends: join(zenith, "demo/tsconfig.json"),
      include: [join(zenith, "demo/*.ts"), join(zenith, "site/**/*.ts")],
      compilerOptions: { paths: { "zenith-web": [join(pkg, "zenith.d.ts")] } },
    }),
  );
  await run([join(zenith, "node_modules/.bin/tsrs"), "-p", config], zenith);
  await rm(config);
}

async function writePages({ target, outDir }: Options): Promise<void> {
  const bundle = await Bun.build({
    entrypoints: target.entries.map((entry) => join(zenith, entry)),
    naming: "[name].[ext]",
    outdir: outDir,
    target: "browser",
    format: "esm",
    minify: true,
    plugins: [
      {
        name: "zenith-web-glue",
        setup(builder) {
          builder.onResolve({ filter: /^zenith-web$/ }, () => ({
            path: "./pkg/zenith.js",
            external: true,
          }));
        },
      },
    ],
  });
  if (!bundle.success) {
    throw new AggregateError(bundle.logs, "bundling the pages failed");
  }
  for (const page of target.pages) {
    await Bun.write(join(outDir, basename(page)), Bun.file(join(zenith, page)));
  }
  for (const picture of new Bun.Glob("*.webp").scanSync(join(zenith, "docs/media"))) {
    await Bun.write(join(outDir, "media", picture), Bun.file(join(zenith, "docs/media", picture)));
  }
  if (target.standsAlone) {
    await copyEarth(outDir);
  }
}

async function forgetLibraries(deps: string, library: string): Promise<void> {
  const everyFeatureSetWrites = new Set(["zenith_web", library]);
  for (const name of everyFeatureSetWrites) {
    for (const file of [`${name}.wasm`, `lib${name}.rlib`]) {
      await rm(join(deps, file), { force: true });
    }
  }
}

async function build(options: Options): Promise<number> {
  const manifest = options.manifest ?? join(zenith, "web/Cargo.toml");
  const library = await libraryName(manifest);
  const cargo = [
    "cargo",
    "build",
    "--lib",
    "--manifest-path",
    manifest,
    "--target",
    "wasm32-unknown-unknown",
    "--profile",
    "web",
    "--target-dir",
    options.targetDir,
  ];
  if (options.features !== null) {
    cargo.push("--no-default-features", "--features", options.features.join(","));
  }
  const built = join(options.targetDir, "wasm32-unknown-unknown", "web");
  const compiled = join(built, `${library}.wasm`);
  await forgetLibraries(join(built, "deps"), library);
  const cargoHome = process.env.CARGO_HOME ?? join(homedir(), ".cargo");
  await run(cargo, zenith, {
    CARGO_PROFILE_WEB_OPT_LEVEL: options.optLevel,
    RUSTFLAGS: [
      process.env.RUSTFLAGS,
      `--remap-path-prefix=${resolve(zenith, "..")}=/src`,
      `--remap-path-prefix=${cargoHome}=/cargo`,
    ].filter(Boolean).join(" "),
  });

  const pkg = join(options.outDir, "pkg");
  await rm(options.outDir, { recursive: true, force: true });
  await mkdir(pkg, { recursive: true });
  await run(
    [
      join(zenith, ".tools/bin/wasm-bindgen"),
      "--target",
      "web",
      "--out-dir",
      pkg,
      "--out-name",
      "zenith",
      compiled,
    ],
    zenith,
  );
  const wasm = join(pkg, "zenith_bg.wasm");
  const named = join(options.targetDir, `${library}.named.wasm`);
  const wasmOpt = join(zenith, ".tools/bin/wasm-opt");
  await run([wasmOpt, ...WASM_FEATURES, `-${options.wasmOpt}`, "--debuginfo", wasm, "-o", named], zenith);
  await run([wasmOpt, ...WASM_FEATURES, "--strip-debug", "--strip-producers", named, "-o", wasm], zenith);

  if (options.manifest === null) {
    await checkPages(options.outDir, pkg);
    await writePages(options);
  }

  const wasmSizes = await sizes(wasm);
  const glueSizes = await sizes(join(pkg, "zenith.js"));
  const rows: [string, Sizes][] = [
    ["zenith_bg.wasm", wasmSizes],
    ["zenith.js", glueSizes],
    ...(await Promise.all(
      options.target.entries.map(async (entry): Promise<[string, Sizes]> => {
        const script = `${basename(entry, ".ts")}.js`;
        return [script, await sizes(join(options.outDir, script))];
      }),
    )),
  ];
  const lines = rows.map(
    ([name, entry]) =>
      `${name.padEnd(16)} raw ${kib(entry.raw).padStart(11)}  gzip ${kib(entry.gzip).padStart(11)}  brotli ${kib(entry.brotli).padStart(11)}`,
  );
  const attribution = attribute(new Uint8Array(await Bun.file(named).arrayBuffer()));
  lines.push("", `wasm by crate (after wasm-opt -${options.wasmOpt}; named copy ${named})`, formatAttribution(attribution, ATTRIBUTION_ROWS), "");
  const shipped = wasmSizes.brotli + glueSizes.brotli;
  lines.push(`wasm + glue brotli ${kib(shipped)} (${shipped} bytes) of ${kib(BROTLI_BUDGET_BYTES)} budget`);
  await Bun.write(Bun.stdout, `${lines.join("\n")}\nout ${options.outDir}\n`);
  return shipped;
}

async function gate(options: Options, shipped: number): Promise<void> {
  if (shipped > BROTLI_BUDGET_BYTES) {
    throw new Error(`wasm + glue exceed the brotli budget by ${kib(shipped - BROTLI_BUDGET_BYTES)}`);
  }
  if (options.manifest !== null) {
    return;
  }
  const key = ratchetKey(options.features);
  const flags = options.features === null ? "" : ` --features ${options.features.join(",")}`;
  const tuned = options.optLevel !== SHIPPING_OPT_LEVEL || options.wasmOpt !== SHIPPING_WASM_OPT;
  if (options.updateRatchet) {
    if (tuned) {
      throw new Error("--update-ratchet records the shipping configuration; drop --opt-level and --wasm-opt");
    }
    const limit = await writeRatchet(key, shipped);
    await Bun.write(Bun.stdout, `ratchet ${key}: ${limit} bytes written to ${RATCHET_PATH}\n`);
    return;
  }
  const entry = (await readRatchet())[key];
  if (entry === undefined) {
    await Bun.write(Bun.stdout, `ratchet: no entry for features ${key} in ${RATCHET_PATH}; add one with bun tools/build.ts${flags} --update-ratchet\n`);
    return;
  }
  if (tuned) {
    await Bun.write(Bun.stdout, `ratchet ${key}: not checked for a non-shipping --opt-level or --wasm-opt\n`);
    return;
  }
  if (shipped > entry.brotliBytes) {
    throw new Error(
      `wasm + glue brotli ${shipped} bytes exceed the ratchet of ${entry.brotliBytes} bytes for features ${key} by ${kib(shipped - entry.brotliBytes)}.\n` +
        `Find the growth in the "wasm by crate" table above. If it is intended, raise the ratchet with:\n  bun tools/build.ts${flags} --update-ratchet`,
    );
  }
  await Bun.write(Bun.stdout, `ratchet ${key}: ${shipped} of ${entry.brotliBytes} bytes\n`);
}

try {
  const options = parseOptions(Bun.argv.slice(2));
  await gate(options, await build(options));
} catch (error) {
  const usage = error instanceof UsageError ? `\n${USAGE}` : "";
  await Bun.write(Bun.stderr, `build failed: ${error instanceof Error ? error.message : String(error)}${usage}\n`);
  process.exit(1);
}
