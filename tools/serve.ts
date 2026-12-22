import { mkdir } from "node:fs/promises";
import { extname, join, resolve, sep } from "node:path";

const zenith = resolve(import.meta.dir, "..");
const reports = join(zenith, "reports");
const assets = join(zenith, "assets");
const MAX_BODY_BYTES = 2 * 1024 * 1024 * 1024;
const NAME = /^[A-Za-z0-9_.-]{1,64}$/;
const MIME: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json",
  ".wasm": "application/wasm",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".mp4": "video/mp4",
  ".webm": "video/webm",
  ".avif": "image/avif",
  ".ktx2": "image/ktx2",
  ".glb": "model/gltf-binary",
  ".gltf": "model/gltf+json",
  ".bin": "application/octet-stream",
  ".hdr": "application/octet-stream",
  ".map": "application/json",
  ".ts": "text/plain; charset=utf-8",
  ".md": "text/markdown; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
};

type Options = { dir: string; port: number };

function parseOptions(argv: string[]): Options {
  const options: Options = { dir: join(zenith, "dist"), port: 4310 };
  for (let index = 0; index < argv.length; index += 2) {
    const flag = argv[index];
    const value = argv[index + 1];
    if (value === undefined) {
      throw new Error(`${flag} needs a value`);
    }
    if (flag === "--dir") {
      options.dir = resolve(value);
    } else if (flag === "--port") {
      options.port = Number.parseInt(value, 10);
      if (!Number.isInteger(options.port) || options.port <= 0 || options.port > 65535) {
        throw new Error(`--port expects a port number, got ${value}`);
      }
    } else {
      throw new Error(`unknown flag ${flag}; usage: bun tools/serve.ts [--dir DIR] [--port N]`);
    }
  }
  return options;
}

function within(root: string, relative: string): string | null {
  const path = resolve(root, `.${sep}${relative}`);
  return path === root || path.startsWith(root + sep) ? path : null;
}

async function staticFile(root: string, relative: string): Promise<Response> {
  const path = within(root, relative === "" ? "index.html" : relative);
  if (path === null) {
    return new Response("forbidden", { status: 403 });
  }
  const file = Bun.file(path);
  if (!(await file.exists())) {
    return new Response("not found", { status: 404 });
  }
  return new Response(file, {
    headers: {
      "content-type": MIME[extname(path).toLowerCase()] ?? "application/octet-stream",
      "cache-control": "no-store",
      "cross-origin-opener-policy": "same-origin",
      "cross-origin-embedder-policy": "require-corp",
    },
  });
}

function videoExtension(type: string): string | null {
  const base = type.split(";")[0]?.trim().toLowerCase();
  if (base === "video/mp4") {
    return ".mp4";
  }
  if (base === "video/webm") {
    return ".webm";
  }
  return null;
}

async function save(request: Request, url: URL, extension: string): Promise<Response> {
  const name = url.searchParams.get("name") ?? "";
  if (!NAME.test(name)) {
    return new Response(`name must match ${NAME.source}`, { status: 400 });
  }
  const body = new Uint8Array(await request.arrayBuffer());
  if (extension === ".json") {
    JSON.parse(new TextDecoder().decode(body));
  }
  await mkdir(reports, { recursive: true });
  const path = join(reports, `${name}${extension}`);
  await Bun.write(path, body);
  return Response.json({ saved: path, bytes: body.byteLength });
}

const options = parseOptions(Bun.argv.slice(2));
const server = Bun.serve({
  port: options.port,
  maxRequestBodySize: MAX_BODY_BYTES,
  async fetch(request) {
    const url = new URL(request.url);
    const path = decodeURIComponent(url.pathname);
    if (request.method === "POST" && path === "/report") {
      return save(request, url, ".json");
    }
    if (request.method === "POST" && path === "/shot") {
      return save(request, url, ".png");
    }
    if (request.method === "POST" && path === "/video") {
      const extension = videoExtension(request.headers.get("content-type") ?? "");
      if (extension === null) {
        return new Response("content-type must be video/mp4 or video/webm", { status: 415 });
      }
      return save(request, url, extension);
    }
    if (request.method !== "GET" && request.method !== "HEAD") {
      return new Response("method not allowed", { status: 405 });
    }
    if (path.startsWith("/assets/")) {
      return staticFile(assets, path.slice("/assets/".length));
    }
    return staticFile(options.dir, path.slice(1));
  },
  error(error) {
    return new Response(`server error: ${error.message}`, { status: 500 });
  },
});

await Bun.write(Bun.stdout, `serving ${options.dir} and ${assets} on http://localhost:${server.port}\n`);
