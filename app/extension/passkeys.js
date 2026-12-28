// In the page itself, before its own scripts: its request for a passkey, or
// to have one made, is
// offered to Commonty first, and goes to the browser's own window when there
// is none, or the person wants that. The page sees this and may change it:
// nothing it says is believed further on (docs/design/extension.md, Passkeys)
{
  const own = globalThis.CredentialsContainer?.prototype, browsers = own?.get, makes = own?.create;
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

    const ES256 = -7;
    // the worker's answer to `ask`; null where the browser is to go on
    const answer = async (ask, signal) => {
      const stop = () => tell({ n: ask.n, stop: true });
      const v = await new Promise((done) => {
        waiting.set(ask.n, done);
        signal?.addEventListener("abort", () => { stop(); done(null); }, { once: true });
        tell(ask);
      });
      waiting.delete(ask.n);
      return v;
    };
    // a new one, as the browser's own would be: its public half
    const born = (v, props) => {
      const show = (o) => Object.fromEntries(Object.entries(o).map(([k, value]) => [k, { value, enumerable: true }]));
      const transports = ["hybrid", "internal"], extensions = () => (props ? { credProps: { rk: true } } : {});
      const response = Object.create(AuthenticatorAttestationResponse.prototype, show({ clientDataJSON: bytes(v.client), attestationObject: bytes(v.object),
        getTransports: () => [...transports], getAuthenticatorData: () => bytes(v.data), getPublicKey: () => bytes(v.public), getPublicKeyAlgorithm: () => ES256 }));
      const plain = () => ({ id: v.id, rawId: v.id, type: "public-key", authenticatorAttachment: "platform", clientExtensionResults: extensions(),
        response: { clientDataJSON: v.client, attestationObject: v.object, authenticatorData: v.data, transports: [...transports], publicKey: v.public, publicKeyAlgorithm: ES256 } });
      return Object.create(PublicKeyCredential.prototype, show({ id: v.id, rawId: bytes(v.id), type: "public-key", authenticatorAttachment: "platform", response, getClientExtensionResults: extensions, toJSON: plain }));
    };

    own.create = async function create(options) {
      const k = options?.publicKey, browser = () => makes.call(this, options);
      // made by itself, on a security key, or with more than a key: the browser's
      if (!k?.challenge || !k.user?.id || options.mediation === "conditional" || k.authenticatorSelection?.authenticatorAttachment === "cross-platform"
        || k.attestation === "enterprise" || k.extensions?.prf || k.extensions?.largeBlob) return browser();
      if (options.signal?.aborted) return browser();
      let ask;
      try {
        if (![...k.pubKeyCredParams ?? []].some((p) => p.type === "public-key" && p.alg === ES256)) return browser();
        ask = { n: ++n, make: true, rp: String(k.rp?.id ?? location.hostname), challenge: code(k.challenge), handle: code(k.user.id), user: String(k.user.name ?? ""), display: String(k.user.displayName ?? ""),
          verify: k.authenticatorSelection?.userVerification === "required", allow: [...k.excludeCredentials ?? []].filter((c) => c.type === "public-key").map((c) => code(c.id)) };
      } catch { return browser(); }
      const v = await answer(ask, options.signal);
      return v ? born(v, k.extensions?.credProps === true) : browser();
    };

    // one to be offered under a field, for as long as the page is open: in our
    // menu and in the browser's, whichever is pressed first. The page hears of
    // ours only then
    async function under(options, ask) {
      const c = new AbortController(), signal = options.signal, end = () => c.abort(signal.reason);
      signal?.addEventListener("abort", end, { once: true });
      const ours = new Promise((done) => waiting.set(ask.n, (v) => { if (v) done(made(v)); }));
      const browsers1 = browsers.call(this, { ...options, signal: c.signal });
      tell({ ...ask, under: true });
      try {
        const v = await Promise.race([ours, browsers1]);
        browsers1.catch(() => {});
        c.abort();
        return v;
      } finally {
        waiting.delete(ask.n);
        signal?.removeEventListener("abort", end);
        tell({ n: ask.n, stop: true });
      }
    }

    own.get = async function get(options) {
      const k = options?.publicKey, browser = () => browsers.call(this, options);
      // without a question: the browser's
      if (!k?.challenge || options.mediation === "silent" || k.extensions?.prf || k.extensions?.largeBlob) return browser();
      if (options.signal?.aborted) return browser();
      let ask;
      try {
        ask = { n: ++n, rp: String(k.rpId ?? location.hostname), challenge: code(k.challenge), verify: k.userVerification === "required",
          allow: [...k.allowCredentials ?? []].filter((c) => c.type === "public-key").map((c) => code(c.id)) };
      } catch { return browser(); }
      if (options.mediation === "conditional") return under.call(this, options, ask);
      const v = await answer(ask, options.signal);
      // also the browser's own way to say that the page has ended it
      return v ? made(v) : browser();
    };
  }
}
