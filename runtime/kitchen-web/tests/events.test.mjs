// A subscription from the page (`ask` and `kitchenWatch` in kitchen-transport.js), against a fake
// session and a fake `fetch`: many answers, taken back, refused; and the goodbye of a closed page.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const page = readFileSync(new URL("../web/kitchen-transport.js", import.meta.url), "utf8");
// The script as a page with these globals runs it
const load = (globals) => {
  new Function("globalThis", "WebTransport", "fetch", page)(globals, globals.WebTransport, globals.fetch);
  return globals;
};
const bytes = (...values) => Uint8Array.from(values);
const plain = (view) => Array.from(view);
// A message as the server frames it: `flag` first over Connect
const framed = (message, flag) => {
  const head = flag === undefined ? [] : [flag];
  return bytes(...head, 0, 0, 0, message.length, ...message);
};
const turn = () => new Promise((done) => setTimeout(done, 0));

const session = () => {
  const seen = { asked: [], closed: 0, cancelled: 0, listeners: {} };
  let leave;
  class WebTransport {
    ready = Promise.resolve();
    closed = new Promise((done) => (leave = done));
    async createBidirectionalStream() {
      const stream = { sent: [] };
      stream.readable = new ReadableStream({
        start: (to) => void (stream.answer = (message) => to.enqueue(framed(message))),
        cancel: () => void (seen.cancelled += 1),
      });
      stream.writable = new WritableStream({ write: (chunk) => void stream.sent.push(...chunk) });
      seen.asked.push(stream);
      return stream;
    }
    close() {
      seen.closed += 1;
      leave();
    }
  }
  const globals = load({
    WebTransport,
    addEventListener: (name, listener) => void (seen.listeners[name] = listener),
    removeEventListener: (name) => void delete seen.listeners[name],
  });
  return { seen, open: () => globals.kitchenTransport.open("https://here", bytes()) };
};

test("a call over WebTransport has as many answers as come, until it is stopped", async () => {
  const { seen, open } = session();
  const asked = (await open()).ask(bytes(7, 8));
  await turn();
  const stream = seen.asked[1]; // after the control stream
  assert.deepEqual(stream.sent, [0, 0, 0, 2, 7, 8]);
  stream.answer([1]);
  stream.answer([2, 3]);
  assert.deepEqual(plain(await asked.next()), [1]);
  assert.deepEqual(plain(await asked.next()), [2, 3]);
  asked.stop();
  await turn();
  assert.equal(seen.cancelled, 1);
});

test("a page that goes says goodbye, one the browser keeps does not", async () => {
  const { seen, open } = session();
  await open();
  seen.listeners.pagehide({ persisted: true });
  assert.equal(seen.closed, 0);
  seen.listeners.pagehide({ persisted: false });
  assert.equal(seen.closed, 1);
  await turn();
  assert.equal(seen.listeners.pagehide, undefined, "a session that ended listens no more");
});

test("a subscription over fetch is read as it comes, to its end", async () => {
  let asked, answer;
  const body = new ReadableStream({ start: (to) => void (answer = to) });
  const { kitchenWatch } = load({
    fetch: async (url, init) => {
      asked = { url, ...init };
      return { ok: true, body };
    },
  });
  const events = kitchenWatch("https://here/Watch", { authorization: "Bearer t" }, bytes(9));
  answer.enqueue(framed([1, 2], 0));
  assert.deepEqual(plain(await events.next()), [1, 2]);
  assert.equal(asked.url, "https://here/Watch");
  assert.deepEqual(asked.headers, { authorization: "Bearer t", "content-type": "application/connect+proto" });
  assert.deepEqual(plain(asked.body), [0, 0, 0, 0, 1, 9]);
  answer.enqueue(framed([...new TextEncoder().encode("{}")], 2));
  await assert.rejects(events.next(), /the subscription ended/);
  assert.equal(asked.signal.aborted, false);
  events.stop();
  await turn();
  assert.equal(asked.signal.aborted, true);
});

test("a subscription the server refuses says why", async () => {
  const { kitchenWatch } = load({ fetch: async () => ({ ok: false, status: 401, text: async () => "who are you?" }) });
  await assert.rejects(kitchenWatch("https://here/Watch", {}, bytes()).next(), /401: who are you\?/);
});
