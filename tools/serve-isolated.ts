// A static file server for an app's web build (`apps/desktop/web/dist`), with the two headers a
// page needs for shared memory (threads): the standalone webassembly test, as GitHub Pages serves it.
//
//   bun ../kitchen/tools/serve-isolated.ts apps/desktop/web/dist 8080
//
// The same as dsp-kitchen's `apps/desktop/web/tools/isolated_server.py`.
import { resolve, join, sep } from "node:path";

const root = resolve(Bun.argv[2] ?? ".");
const port = Number(Bun.argv[3] ?? 8080);
const headers = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "require-corp",
  "Cache-Control": "no-store",
};

Bun.serve({
  hostname: "127.0.0.1",
  port,
  async fetch(req) {
    let path = join(root, decodeURIComponent(new URL(req.url).pathname));
    if (path !== root && !path.startsWith(root + sep)) return new Response("not found", { status: 404, headers });
    if (path.endsWith(sep) || path === root) path = join(path, "index.html");
    let file = Bun.file(path);
    if (!(await file.exists())) {
      file = Bun.file(join(path, "index.html"));
      if (!(await file.exists())) return new Response("not found", { status: 404, headers });
    }
    const type = path.endsWith(".wasm") ? { "Content-Type": "application/wasm" } : {};
    return new Response(file, { headers: { ...headers, ...type } });
  },
});
console.log(`Serving ${root} at http://127.0.0.1:${port}/`);
