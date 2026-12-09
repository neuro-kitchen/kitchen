// A helper (helpers.js): loads the app's helper module (`?module=`, built with wasm-bindgen
// --target web), runs its static constructors once (`_initialize`, when it has them), then
// answers each unit with the module's `help(unit)` (a value, or a promise of one). A typed
// array's buffer is transferred back, not copied.
const params = new URL(self.location.href).searchParams;
const module = await import(params.get("module"));
const wasm = await module.default();
wasm._initialize?.();
self.onmessage = async (e) => {
  const unit = e.data;
  try {
    const out = await module.help(unit);
    const transfer = ArrayBuffer.isView(out) ? [out.buffer] : [];
    self.postMessage({ id: unit.id, out }, transfer);
  } catch (err) {
    self.postMessage({ id: unit.id, error: String(err) });
  }
};
