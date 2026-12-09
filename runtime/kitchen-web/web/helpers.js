// Helpers: plain module workers (helper-worker.js) that do an engine's background work on the
// device's other cores, from dsp-kitchen's overview helpers. The engine hands out units of work
// and takes their results back; whatever the helpers have not done, it does itself when asked, so
// they only ever make it faster. The engine (an app's `Engine`) has:
// - `helper_module()`: its helper module's address, relative to this script ("" for none);
// - `helper_next()`: the next unit (a plain object with an `id`, transferable to a worker), or
//   nothing when there is none now;
// - `helper_put(id, out)`: what a helper answered for unit `id`;
// - `helper_failed(id)`: a helper could not do unit `id`.
//
// How many helpers: a ceiling from the device, then adjusted to how fast the page is answered
// (as dsp-kitchen's): the cores less two (the page's drawing and the engine), and no more than
// the memory allows (MB_PER_HELPER each, from half the device's memory). Start at half the
// ceiling; while the page's requests wait longer than SLOW_MS, halve the helpers (a helper stops
// after its unit); while they are answered within QUICK_MS and every helper is busy, add one, at
// most every GROW_EVERY_MS.
const MB_PER_HELPER = 128;
const SLOW_MS = 150;
const QUICK_MS = 60;
const GROW_EVERY_MS = 2000;
// A helper failing this many units in a row: the engine does the rest itself
const MAX_FAILURES = 3;

export function startHelpers(engine, moduleUrl) {
  const ceiling = (() => {
    const cores = navigator.hardwareConcurrency || 4;
    const memoryMb = (navigator.deviceMemory || 4) * 1024;
    return Math.max(1, Math.min(cores - 2, Math.floor(memoryMb / 2 / MB_PER_HELPER)));
  })();
  const script = new URL(`./helper-worker.js?module=${encodeURIComponent(moduleUrl)}`, import.meta.url);
  let target = Math.max(1, Math.floor(ceiling / 2));
  let latency = 0;
  let grown = 0;
  let failures = 0;
  let stopped = false;
  let helpers = [];

  function feed(h) {
    if (stopped) return;
    if (helpers.length > target) {
      h.worker.terminate();
      helpers = helpers.filter((other) => other !== h);
      return;
    }
    const unit = engine.helper_next();
    h.busy = !!unit;
    if (unit) h.worker.postMessage(unit);
  }

  function add() {
    const h = { worker: new Worker(script, { type: "module" }), busy: false };
    h.worker.onmessage = (e) => {
      const { id, out, error } = e.data;
      if (error !== undefined) {
        engine.helper_failed(id);
        console.warn(`a helper failed (${error})`);
        if (++failures >= MAX_FAILURES) {
          stopped = true;
          for (const other of helpers) other.worker.terminate();
          helpers = [];
          console.warn("helpers stopped: the engine does their work itself");
          return;
        }
      } else {
        failures = 0;
        try {
          engine.helper_put(id, out);
        } catch (err) {
          console.warn("a helper's answer did not fit", err);
        }
      }
      feed(h);
      grow();
    };
    h.worker.onerror = (e) => {
      console.warn("a helper stopped", e.message);
      e.preventDefault();
    };
    helpers.push(h);
    feed(h);
  }

  function grow() {
    const now = performance.now();
    if (!stopped && latency < QUICK_MS && target < ceiling && now - grown > GROW_EVERY_MS && helpers.every((h) => h.busy)) {
      target++;
      grown = now;
      add();
    }
  }

  for (let i = 0; i < target; i++) add();
  console.info(`helpers: ${target} (up to ${ceiling} on this device)`);
  return {
    // How long the page waited for an answer (ms): what the helpers adapt to
    answered(ms) {
      latency = latency ? 0.7 * latency + 0.3 * ms : ms;
      if (latency > SLOW_MS && target > 1) {
        target = Math.max(1, Math.floor(target / 2));
        latency = 0;
      }
    },
    // New work may be waiting (an answer queued some): wake the idle helpers
    poke() {
      for (const h of helpers) if (!h.busy) feed(h);
    },
  };
}
