// In the page itself, before its own scripts: its request for a passkey is
// offered to Commonty first, and goes to the browser's own window when there
// is none, or the person wants that. The page sees this and may change it:
// nothing it says is believed further on (docs/design/extension.md, Passkeys)
{
  const own = globalThis.CredentialsContainer?.prototype, browsers = own?.get;
  if (browsers && globalThis.PublicKeyCredential && top === self) {
    const code = (b) => btoa(Array.from(new Uint8Array(b.buffer ?? b, b.byteOffset ?? 0, b.byteLength), (x) => String.fromCharCode(x)).join("")).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
    const bytes = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0)).buffer;
    const waiting = new Map();
    let n = 0;
    addEventListener("commonty-passkey-answer", (e) => {
      let m = null;
      try { m = JSON.parse(e.detail); } catch { return; }
      waiting.get(m?.n)?.(m.answer ?? null);
    });
    const tell = (m) => dispatchEvent(new CustomEvent("commonty-passkey", { detail: JSON.stringify(m) }));

    // as the browser's own would be
    const made = (v) => {
      const show = (o) => Object.fromEntries(Object.entries(o).map(([k, value]) => [k, { value, enumerable: true }]));
      const response = Object.create(AuthenticatorAssertionResponse.prototype, show({ clientDataJSON: bytes(v.client), authenticatorData: bytes(v.data), signature: bytes(v.signature), userHandle: v.user ? bytes(v.user) : null }));
      const plain = () => ({ id: v.id, rawId: v.id, type: "public-key", authenticatorAttachment: "platform", clientExtensionResults: {},
        response: { clientDataJSON: v.client, authenticatorData: v.data, signature: v.signature, ...(v.user && { userHandle: v.user }) } });
      return Object.create(PublicKeyCredential.prototype, show({ id: v.id, rawId: bytes(v.id), type: "public-key", authenticatorAttachment: "platform", response, getClientExtensionResults: () => ({}), toJSON: plain }));
    };

    own.get = async function get(options) {
      const k = options?.publicKey, browser = () => browsers.call(this, options);
      // by itself under a field, or without a question: the browser's
      if (!k?.challenge || options.mediation === "conditional" || options.mediation === "silent" || k.extensions?.prf || k.extensions?.largeBlob) return browser();
      if (options.signal?.aborted) return browser();
      let ask;
      try {
        ask = { n: ++n, rp: String(k.rpId ?? location.hostname), challenge: code(k.challenge), verify: k.userVerification === "required",
          allow: [...k.allowCredentials ?? []].filter((c) => c.type === "public-key").map((c) => code(c.id)) };
      } catch { return browser(); }
      const stop = () => tell({ n: ask.n, stop: true });
      const v = await new Promise((done) => {
        waiting.set(ask.n, done);
        options.signal?.addEventListener("abort", () => { stop(); done("stopped"); }, { once: true });
        tell(ask);
      });
      waiting.delete(ask.n);
      // the browser's own way to say that the page has ended it
      return v && v !== "stopped" ? made(v) : browser();
    };
  }
}
