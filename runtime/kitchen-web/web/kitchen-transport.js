// WebTransport for kitchen-web's page link (`globalThis.kitchenTransport`), as lucem's loader does
// it: kept in JavaScript so the Rust side stays off web-sys's unstable WebTransport bindings.
// Load it before the app's module: <script src="kitchen-transport.js"></script>.
//
// Messages are a 4-byte big-endian length, then the bytes. `open(url, hash)` connects (a
// self-signed certificate is accepted by its SHA-256 only) and opens the control stream (who the
// page is, as JSON); `ask(bytes)` opens a stream for one call: `next()` resolves with its next
// answer, and `stop()` says that no more are wanted. A page that closes closes its session, so the
// server knows at once that it left. `closed()` resolves with why, once the session is over from
// whichever side.
//
// `globalThis.kitchenWatch(url, headers, bytes)` is `ask` for a subscription where UDP is blocked:
// Connect's streaming call over `fetch`.
(() => {
  const frame = (bytes) => {
    const out = new Uint8Array(4 + bytes.length);
    new DataView(out.buffer).setUint32(0, bytes.length);
    out.set(bytes, 4);
    return out;
  };
  // The bytes received sit in `buf[start..end]`, which doubles when full: a large answer comes in
  // thousands of pieces, and copying all of them again at each piece held the page for seconds.
  // `lead`: bytes before each length (Connect's flags); `flag` is the last message's.
  const framed = (reader, lead = 0) => {
    const head = lead + 4;
    let flag = 0;
    let buf = new Uint8Array(1 << 16), start = 0, end = 0;
    const need = async (n) => {
      while (end - start < n) {
        const { value, done } = await reader.read();
        if (done) throw new Error("the stream closed");
        if (end + value.length > buf.length) {
          const kept = end - start;
          const roomy = new Uint8Array(Math.max(2 * buf.length, kept + value.length));
          roomy.set(buf.subarray(start, end));
          buf = roomy;
          start = 0;
          end = kept;
        }
        buf.set(value, end);
        end += value.length;
      }
    };
    return {
      async next() {
        await need(head);
        const len = new DataView(buf.buffer, buf.byteOffset + start).getUint32(lead);
        if (lead) flag = buf[start];
        await need(head + len);
        // A view, not a copy: a later piece is written after it, or into a new buffer
        const out = buf.subarray(start + head, start + head + len);
        start += head + len;
        return out;
      },
      get flag() {
        return flag;
      },
    };
  };
  // What a call gives while it still opens (`opening`: a promise of `{next, stop}`)
  const asked = (opening) => {
    opening.catch(() => {});
    return {
      next: async () => (await opening).next(),
      stop() {
        opening.then((call) => call.stop(), () => {});
      },
    };
  };
  // An end the server told, not a connection that broke
  const said = (why) => Object.assign(new Error(why), { said: true });
  globalThis.kitchenWatch = (url, headers, bytes) => {
    const abort = new AbortController();
    const open = async () => {
      const body = new Uint8Array(5 + bytes.length);
      new DataView(body.buffer).setUint32(1, bytes.length);
      body.set(bytes, 5);
      const type = { "content-type": "application/connect+proto" };
      const response = await fetch(url, { method: "POST", headers: { ...headers, ...type }, body, signal: abort.signal });
      if (!response.ok) throw said(`${response.status}: ${await response.text()}`);
      const answers = framed(response.body.getReader(), 1);
      return {
        async next() {
          const answer = await answers.next();
          if (!(answers.flag & 2)) return answer;
          // The last frame: how the stream ended, as JSON
          const { error } = JSON.parse(new TextDecoder().decode(answer) || "{}");
          throw said(error?.message ?? "the subscription ended");
        },
        stop: () => abort.abort(),
      };
    };
    return asked(open());
  };
  if (!("WebTransport" in globalThis)) return;
  globalThis.kitchenTransport = {
    async open(url, hash) {
      const options = hash && hash.length ? { serverCertificateHashes: [{ algorithm: "sha-256", value: hash.slice() }] } : {};
      const wt = new WebTransport(url, options);
      await wt.ready;
      const control = await wt.createBidirectionalStream();
      const writer = control.writable.getWriter();
      const reader = framed(control.readable.getReader());
      const encoder = new TextEncoder(), decoder = new TextDecoder();
      // Kept by the browser to come back to (`persisted`), the page is not gone
      const leave = (event) => {
        if (!event.persisted) wt.close();
      };
      globalThis.addEventListener?.("pagehide", leave);
      const over = () => globalThis.removeEventListener?.("pagehide", leave);
      wt.closed.then(over, over);
      const ended = wt.closed.then(
        (info) => info?.reason || "the session ended",
        (error) => String(error?.message || error || "the connection was lost"),
      );
      return {
        control: {
          send: async (text) => writer.write(frame(encoder.encode(text))),
          next: async () => decoder.decode(await reader.next()),
        },
        ask(bytes) {
          const open = async () => {
            const stream = await wt.createBidirectionalStream();
            const w = stream.writable.getWriter();
            await w.write(frame(bytes));
            // Our side ends here, not awaited: a server that answered at once may close the stream
            // first, and the close then "fails" although the answer is there
            w.close().catch(() => {});
            const reader = stream.readable.getReader();
            return {
              next: framed(reader).next,
              stop: () => void reader.cancel().catch(() => {}),
            };
          };
          return asked(open());
        },
        closed: () => ended,
        close() {
          wt.close();
        },
      };
    },
  };
})();
