// The start page every neuro-kitchen web app shares (kitchen-web `web/start/`). It reads the app's
// `app.json`, shows the app's mark and name, and starts the app's download at once; while it
// downloads, it finds what this browser offers:
//
// - Drawing: WebGPU where it is presented fast, else WebGL2; never in software (the page would
//   crawl): the page then says how to turn the GPU on.
// - Threads: the page must be cross-origin isolated. A kitchen server sends the headers; a host
//   that cannot (GitHub Pages) gets them from `isolate-sw.js`, after one reload.
// - Compute: on the server that served the page (it answers `app.json`'s `serve_probe`), else in
//   an engine worker of the page.
// - Skip: stops waiting on a check that hangs (a WebGPU adapter request can take seconds); what is
//   known by then is used (WebGL2 for drawing).
//
// The app's module is fetched with its progress shown. A host that compresses (a kitchen server
// sends the `.br` beside each file) is used as it is; a plain host (GitHub Pages, `python -m
// http.server`) gets the `.gz` the build wrote, inflated here with `DecompressionStream`.
// What the app reads at start is `window[app.global]`: {drawing, server, renderer, threads}.
// `?gpu=webgl` / `?gpu=webgpu` force the drawing backend (for measuring only).

const note = document.getElementById("note");
const params = new URLSearchParams(location.search);
const $ = (sel) => note.querySelector(sel);
const escape = (s) => String(s).replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const mb = (bytes) => (bytes / 1e6).toFixed(1);

const app = await fetch("./app.json", { cache: "no-cache" }).then((r) => {
  if (!r.ok) throw new Error(`app.json: ${r.status}`);
  return r.json();
});

// ---- The app's look ------------------------------------------------------------------------
function brand() {
  document.title = app.title ?? app.name;
  $(".brand").textContent = app.name;
  if (app.font?.file) {
    const face = new FontFace(app.font.family, `url(${app.font.file})`, { weight: String(app.font.weight ?? 600) });
    document.fonts.add(face);
    face.load().catch(() => {});
    document.documentElement.style.setProperty("--brand-font", `"${app.font.family}", system-ui, sans-serif`);
    document.documentElement.style.setProperty("--brand-weight", String(app.font.weight ?? 600));
  }
  const light = matchMedia("(prefers-color-scheme: light)");
  const paint = () => {
    const colors = (light.matches ? app.colors?.light : app.colors?.dark) ?? {};
    for (const [k, v] of Object.entries(colors)) document.documentElement.style.setProperty(`--${k}`, v);
  };
  paint();
  light.addEventListener("change", paint);
  // The mark: the app's paths, drawn in --accent-2, with the first one swept in --fg
  const g = $(".mark-paths");
  const ns = "http://www.w3.org/2000/svg";
  for (const d of app.mark?.paths ?? []) {
    const p = document.createElementNS(ns, "path");
    p.setAttribute("d", d);
    p.setAttribute("stroke", "var(--accent-2)");
    p.setAttribute("stroke-width", "2.8");
    g.append(p);
  }
  if (app.mark?.paths?.length && app.mark.sweep !== false) {
    const s = document.createElementNS(ns, "path");
    s.setAttribute("d", app.mark.paths[0]);
    s.setAttribute("class", "sweep");
    s.setAttribute("pathLength", "100");
    s.setAttribute("stroke", "var(--fg)");
    s.setAttribute("stroke-width", "3");
    g.append(s);
  }
  // The tab's icon: the mark on the app's dark ground
  if (app.mark?.paths?.length) {
    const dark = app.colors?.dark ?? {};
    const svg =
      `<svg xmlns="${ns}" viewBox="0 0 80 80" fill="none"><rect width="80" height="80" rx="18" fill="${dark.bg ?? "#0e1116"}"/>` +
      app.mark.paths.map((d) => `<path d="${d}" stroke="${dark["accent-2"] ?? "#9cc25a"}" stroke-width="4.2" stroke-linecap="round" stroke-linejoin="round"/>`).join("") +
      `</svg>`;
    const link = document.createElement("link");
    link.rel = "icon";
    link.href = `data:image/svg+xml,${encodeURIComponent(svg)}`;
    document.head.append(link);
  }
  document.body.classList.add("ready");
}

// ---- Rows ----------------------------------------------------------------------------------
const step = (name, state, detail) => {
  const li = note.querySelector(`[data-step="${name}"]`);
  if (!li) return;
  li.className = state;
  if (detail !== undefined) li.querySelector(".detail").textContent = detail;
};
const say = (html) => {
  note.innerHTML = `<div class="message">${html}</div>`;
};

// ---- Checks --------------------------------------------------------------------------------
/** Hardware WebGL2: refused when the browser would draw in software. */
function webgl() {
  const gl = document.createElement("canvas").getContext("webgl2", { failIfMajorPerformanceCaveat: true });
  if (!gl) return null;
  const ext = gl.getExtension("WEBGL_debug_renderer_info");
  const renderer = String(ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER));
  gl.getExtension("WEBGL_lose_context")?.loseContext();
  return /swiftshader|llvmpipe|softpipe|software|basic render/i.test(renderer) ? null : renderer;
}

/** A hardware WebGPU adapter's description, or null. */
async function webgpu() {
  if (!navigator.gpu) return null;
  try {
    const adapter = await navigator.gpu.requestAdapter({ powerPreference: "high-performance" });
    if (!adapter || adapter.isFallbackAdapter || adapter.info?.isFallbackAdapter) return null;
    return `${adapter.info?.vendor ?? ""} ${adapter.info?.architecture ?? ""}`.trim() || "WebGPU";
  } catch {
    return null;
  }
}

// Skip: resolves the checks still running with what is known
let skip;
const skipped = new Promise((resolve) => (skip = resolve));
const orSkip = (promise, fallback) => Promise.race([promise, skipped.then(() => fallback)]);

// ---- The app's download --------------------------------------------------------------------
/**
 * The app's module bytes as a Response (`application/wasm`, streamed), its progress shown.
 * `app.app.wasm` is the file; `bytes` its size, `br` / `gz` the compressed sizes the build wrote.
 */
async function download() {
  const file = app.app.wasm;
  const raw = app.app.bytes ?? 0;
  const bar = $(".bar"), fill = $(".bar-fill"), label = $(".bytes");
  let response = await fetch(file);
  if (!response.ok) throw new Error(`${file}: ${response.status}`);
  // What travels: the server's encoding (a kitchen server sends .br), else the .gz beside it
  let encoded = response.headers.get("content-encoding");
  let stream = response.body;
  if (!encoded && app.app.gz && "DecompressionStream" in window) {
    const gz = await fetch(`${file}.gz`);
    if (gz.ok) {
      response.body.cancel().catch(() => {});
      stream = gz.body.pipeThrough(new DecompressionStream("gzip"));
      encoded = "gzip";
    }
  }
  const wire = encoded === "br" ? app.app.br : encoded === "gzip" ? app.app.gz : raw;
  const total = wire || raw;
  step("app", "running", total ? `${mb(total)} MB` : "");
  if (!raw) bar.classList.add("waiting");
  // Progress in the module's bytes, shown as what travels (a compressed share of it)
  let seen = 0;
  const counted = stream.pipeThrough(
    new TransformStream({
      transform(chunk, out) {
        seen += chunk.byteLength;
        if (raw) {
          const share = Math.min(seen / raw, 1);
          fill.style.width = `${(share * 100).toFixed(1)}%`;
          label.textContent = `${mb(share * total)} / ${mb(total)} MB`;
        }
        out.enqueue(chunk);
      },
    }),
  );
  return new Response(counted, { headers: { "content-type": "application/wasm" } });
}

// ---- Start ---------------------------------------------------------------------------------
brand();

// Threads need the page isolated: one reload through the service worker where the host cannot
if (!window.crossOriginIsolated && app.threads !== false && "serviceWorker" in navigator && location.protocol !== "file:") {
  const key = `${app.global ?? "kitchen"}-isolate`;
  if (!sessionStorage.getItem(key)) {
    sessionStorage.setItem(key, "1");
    await navigator.serviceWorker.register(app.isolate ?? "./isolate-sw.js");
    await navigator.serviceWorker.ready;
    location.reload();
    await new Promise(() => {});
  }
}

// kitchen's own page scripts (the server link, files), then the app's; a module loads once, so an
// app that still lists one is not harmed
for (const src of ["./kitchen-transport.js", "./files.js", ...(app.scripts ?? [])]) await import(new URL(src, location.href).href);

const skipButton = $(".skip");
skipButton.hidden = false;
skipButton.addEventListener("click", () => {
  skip();
  skipButton.hidden = true;
});

const moduleBytes = download();
moduleBytes.catch(() => {});

step("drawing", "running", "");
const gl = webgl();
const forced = params.get("gpu");
const gpu = forced === "webgl" ? null : await orSkip(webgpu(), null);
// Chrome on Linux presents a WebGPU canvas slowly (its WebGPU and compositor do not share
// textures there: chrome://gpu says "WebGPU interop: Disabled"; measured 2026-11-15), so it
// draws with WebGL2 even when it has WebGPU
const linuxChrome = /Linux/.test(navigator.userAgent) && !/Android/.test(navigator.userAgent) && /Chrome\//.test(navigator.userAgent);
let drawing = forced ?? (gpu && !linuxChrome ? "webgpu" : gl ? "webgl" : gpu ? "webgpu" : null);
step("drawing", drawing ? "done" : "failed", drawing === "webgpu" ? "WebGPU" : drawing === "webgl" ? "WebGL2" : "software only");

const threads = window.crossOriginIsolated === true;
step(
  "threads",
  threads ? "done" : app.threads === false ? "done" : "failed",
  threads ? String(navigator.hardwareConcurrency ?? "") : "1 (page not isolated)",
);

step("compute", "running", "");
const served = app.serve_probe
  ? await orSkip(
      fetch(app.serve_probe, { cache: "no-store" })
        .then((r) => (r.ok ? r.json() : {}))
        .then((j) => (j.server != null ? String(j.server) : null))
        .catch(() => null),
      null,
    )
  : null;
step("compute", "done", served ? `server ${served}` : (app.engine_label ?? "engine in this tab"));
skipButton.hidden = true;

const server = served != null;
const name = escape(app.title ?? app.name);
if (!threads && app.threads !== false) {
  say(`<h1>This browser cannot run ${name} here</h1>
    <p>The app draws on several threads, which a browser allows only to a page that is
    cross-origin isolated, and this one is not (a service worker could not make it so).</p>
    <p>${app.help?.threads ?? "Open it from the app's server, or in a recent Chrome, Edge or Firefox."}</p>`);
} else if (!drawing && !params.has("software")) {
  say(`<h1>This browser draws without the graphics card</h1>
    <p>${name} draws every frame on the GPU; in software it would be too slow to use.</p>
    <ul>
      <li>Chrome / Edge: Settings → System → <em>Use graphics acceleration when available</em>, then restart; <code>chrome://gpu</code> should say “Hardware accelerated”.</li>
      <li>Firefox: Settings → Performance → <em>Use recommended performance settings</em>; <code>about:support</code> → Graphics.</li>
    </ul>
    <p><a href="?software">Start anyway (slow)</a></p>`);
} else {
  drawing ??= "webgl";
  window[app.global ?? "kitchenWeb"] = { drawing, server, renderer: drawing === "webgpu" ? gpu : gl, threads };
  try {
    const module = await import(new URL(app.app.module, location.href).href);
    await module.default({ module_or_path: await moduleBytes });
    step("app", "done");
    note.remove();
  } catch (e) {
    // A Rust panic arrives here as "unreachable": the app's panic hook left what it was
    const why = window[app.panic ?? "kitchenLastPanic"] ?? String(e);
    say(`<h1>${name} did not start</h1><p><code>${escape(why)}</code></p>`);
  }
}
