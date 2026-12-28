import { stat } from "node:fs/promises";
import { join, resolve } from "node:path";

const zenith = resolve(import.meta.dir, "..");
const LINUX = process.platform === "linux";
const CHROME = LINUX ? "google-chrome" : "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const POLL_MS = 500;
const USAGE =
  "usage: bun tools/browse.ts --page 'bench.html?auto=1&name=x' --wait REPORT_FILE [--browser chrome|safari] [--port 4316] [--timeout SECONDS] [--size 1920x1080] [--chrome-flag FLAG]...";

type Options = {
  browser: "chrome" | "safari";
  page: string;
  wait: string;
  port: number;
  timeoutMs: number;
  size: string;
  chromeFlags: string[];
};

function parse(argv: string[]): Options {
  const options: Options = {
    browser: "chrome",
    page: "",
    wait: "",
    port: 4316,
    timeoutMs: 600_000,
    size: "1920,1080",
    chromeFlags: [],
  };
  for (let index = 0; index < argv.length; index += 2) {
    const flag = argv[index];
    const value = argv[index + 1];
    if (value === undefined) {
      throw new Error(`${flag} needs a value\n${USAGE}`);
    }
    switch (flag) {
      case "--browser":
        if (value !== "chrome" && value !== "safari") {
          throw new Error(`--browser must be chrome or safari\n${USAGE}`);
        }
        options.browser = value;
        break;
      case "--page":
        options.page = value;
        break;
      case "--wait":
        options.wait = value;
        break;
      case "--port":
        options.port = Number.parseInt(value, 10);
        break;
      case "--timeout":
        options.timeoutMs = Number(value) * 1000;
        break;
      case "--size":
        options.size = value.replace("x", ",");
        break;
      case "--chrome-flag":
        options.chromeFlags.push(value);
        break;
      default:
        throw new Error(`unknown flag ${flag}\n${USAGE}`);
    }
  }
  if (options.page.length === 0 || options.wait.length === 0) {
    throw new Error(USAGE);
  }
  return options;
}

async function modified(path: string): Promise<number> {
  try {
    return (await stat(path)).mtimeMs;
  } catch {
    return 0;
  }
}

async function main(): Promise<void> {
  const options = parse(Bun.argv.slice(2));
  const url = `http://localhost:${options.port}/${options.page.replace(/^\//, "")}`;
  const report = join(zenith, "reports", options.wait);
  const before = await modified(report);
  let stop: () => Promise<void>;
  if (options.browser === "chrome") {
    const profile = join(zenith, ".tools", "chrome-web");
    const child = Bun.spawn(
      [
        CHROME,
        ...(LINUX ? ["--enable-gpu", "--enable-features=Vulkan", "--use-angle=vulkan", "--disable-software-rasterizer"] : ["--headless=new"]),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1, EXCLUDE localhost",
        "--disable-background-networking",
        "--no-first-run",
        "--no-default-browser-check",
        `--user-data-dir=${profile}`,
        `--window-size=${options.size}`,
        "--autoplay-policy=no-user-gesture-required",
        ...options.chromeFlags,
        url,
      ],
      { stdout: "ignore", stderr: "ignore" },
    );
    stop = async () => {
      child.kill();
      await child.exited;
    };
  } else {
    const open = Bun.spawn(["open", "-g", "-a", "Safari", url.includes("?") ? `${url}&exit=1` : `${url}?exit=1`]);
    if ((await open.exited) !== 0) {
      throw new Error("open -g -a Safari failed");
    }
    stop = async () => {};
  }
  const deadline = Date.now() + options.timeoutMs;
  try {
    while ((await modified(report)) <= before) {
      if (Date.now() > deadline) {
        throw new Error(`no ${report} within ${options.timeoutMs / 1000} s`);
      }
      await Bun.sleep(POLL_MS);
    }
    await Bun.sleep(POLL_MS);
  } finally {
    await stop();
  }
  await Bun.write(Bun.stdout, `${report}\n`);
}

try {
  await main();
} catch (error) {
  await Bun.write(Bun.stderr, `browse failed: ${error instanceof Error ? error.message : String(error)}\n`);
  process.exit(1);
}
