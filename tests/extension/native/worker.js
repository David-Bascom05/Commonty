// One connection to the host, one message at a time (tests/extension/native.mjs)
let port, waiting;
globalThis.ask = (m) => new Promise((done) => {
  if (!port) {
    port = chrome.runtime.connectNative("org.commonty.proof");
    port.onMessage.addListener((v) => waiting?.(v));
    port.onDisconnect.addListener(() => { const e = chrome.runtime.lastError?.message ?? "ended"; port = undefined; waiting?.({ gone: e }); });
  }
  waiting = done;
  port.postMessage(m);
});
globalThis.time = async (m, n) => {
  const all = [];
  for (let i = 0; i < n; i++) { const t = performance.now(); await ask(m); all.push(performance.now() - t); }
  return all.sort((a, b) => a - b);
};
