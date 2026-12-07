// Files a page opens, for every app the same way (from lucem's and dsp-kitchen's page.js,
// 0.0.15): picking files and folders, and files dropped on the page. Loaded by the start page
// before the app. Each resolves to [{path: "<folder>/<path inside>", file}], or null (closed).
// Nothing is read: a File is a handle until the app reads its bytes.
//
//   kitchenFiles.pickFiles(accept)   the file chooser (accept: ".tif,.png" or "")
//   kitchenFiles.pickFolder()        a folder: File System Access (Chrome, Edge) or the chooser
//   kitchenFiles.onDrop = (files) => …   set by the app when it starts
//
// Folders: hidden folders (.git, .venv…) skipped, at most DEPTH deep and MAX files (a home or a
// project would take minutes to list); names first, then the Files in parallel batches (an
// NWB-Zarr of ~20,000 files took minutes one getFile() at a time).
(() => {
  const MAX = 200000, DEPTH = 10, BATCH = 512;
  const batched = async (items, toFile) => {
    const out = [];
    for (let i = 0; i < items.length; i += BATCH) {
      out.push(...(await Promise.all(items.slice(i, i + BATCH).map(async ([path, it]) => ({ path, file: await toFile(it) })))));
    }
    return out;
  };

  const pickWithInput = (folder, accept) =>
    new Promise((resolve) => {
      const input = document.createElement("input");
      input.type = "file";
      input.multiple = true;
      if (folder) input.webkitdirectory = true;
      else if (accept) input.accept = accept;
      input.onchange = () => resolve([...input.files].map((f) => ({ path: f.webkitRelativePath || f.name, file: f })));
      input.oncancel = () => resolve(null);
      input.click();
    });

  // The browser asks "Let site view files?", which is what happens: the files stay on the
  // computer, the page reads them
  const pickFolder = async () => {
    if (!window.showDirectoryPicker) return pickWithInput(true);
    let root;
    try {
      root = await window.showDirectoryPicker({ mode: "read" });
    } catch {
      return null;
    }
    const handles = [];
    const walk = async (dir, prefix, depth) => {
      for await (const [name, handle] of dir.entries()) {
        if (handles.length >= MAX) return;
        if (handle.kind === "file") handles.push([`${prefix}/${name}`, handle]);
        else if (!name.startsWith(".") && depth < DEPTH) await walk(handle, `${prefix}/${name}`, depth + 1);
      }
    };
    await walk(root, root.name, 0);
    return batched(handles, (h) => h.getFile());
  };

  const files = (globalThis.kitchenFiles = {
    pickFiles: (accept) => pickWithInput(false, accept),
    pickFolder,
    onDrop: null,
  });

  // A drop needs no permission prompt, even for a folder: the person handed the page these files.
  // Folders are walked with the entries API (every browser).
  const hint = document.createElement("div");
  hint.textContent = "Drop to open it in this browser (nothing is uploaded)";
  hint.style.cssText =
    "position:fixed;inset:12px;display:none;place-items:center;border:2px dashed var(--accent);border-radius:12px;" +
    "background:color-mix(in srgb, var(--bg) 85%, transparent);color:var(--fg);font:16px system-ui,sans-serif;z-index:10;pointer-events:none";
  document.body.append(hint);
  const hasFiles = (dragged) => [...(dragged?.types ?? [])].includes("Files");
  let depth = 0;
  window.addEventListener("dragenter", (e) => { if (hasFiles(e.dataTransfer)) { depth++; hint.style.display = "grid"; } }, true);
  window.addEventListener("dragleave", () => { if (--depth <= 0) { depth = 0; hint.style.display = "none"; } }, true);
  window.addEventListener("dragover", (e) => { if (hasFiles(e.dataTransfer)) e.preventDefault(); }, true);
  window.addEventListener("drop", (e) => {
    if (!hasFiles(e.dataTransfer)) return;
    e.preventDefault();
    depth = 0;
    hint.style.display = "none";
    // The entries must be taken now: the drop's list is gone once this handler returns
    const roots = [...e.dataTransfer.items].map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
    const found = [];
    const fileOf = (entry) => new Promise((ok, fail) => entry.file(ok, fail));
    const children = (dir) => new Promise((ok, fail) => {
      const reader = dir.createReader(), all = [];
      const next = () => reader.readEntries((batch) => (batch.length ? (all.push(...batch), next()) : ok(all)), fail);
      next();
    });
    const walk = async (entry, prefix, level) => {
      if (found.length >= MAX) return;
      const path = prefix ? `${prefix}/${entry.name}` : entry.name;
      if (entry.isFile) found.push([path, entry]);
      else if (entry.isDirectory && !entry.name.startsWith(".") && level < DEPTH) {
        for (const child of await children(entry)) await walk(child, path, level + 1);
      }
    };
    (async () => {
      for (const root of roots) await walk(root, "", 0);
      files.onDrop?.(await batched(found, fileOf));
    })().catch((err) => console.error("drop:", err));
  }, true);
})();
