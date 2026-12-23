// Commonty SDK for JavaScript and TypeScript (docs/design/ai.md, Commonty SDK).
// No dependencies. Speaks the agent socket's frames (docs/design/agent.md):
// one byte for the kind (J, D, E), four for the length, then the bytes. A
// connection starts with `hello`, then carries requests for the `ai` service
// only. The program is identified by the kernel and approved once in the app:
// there is no key.
//
//   const ai = await Client.connect();
//   for await (const ev of ai.chat([{ role: "user", content: "Hello" }])) { ... }
import net from "node:net";
import path from "node:path";

export const VERSION = 1;
export const MOST_JSON = 256 * 1024 * 64;

export class SdkError extends Error {}

export function defaultPath() {
  const run = process.env.XDG_RUNTIME_DIR;
  if (!run) throw new SdkError("no agent socket on this system");
  return path.join(run, "commonty", "agent.sock");
}

export function frame(kind, body = Buffer.alloc(0)) {
  const head = Buffer.alloc(5);
  head.write(kind, 0, "latin1");
  head.writeUInt32BE(body.length, 1);
  return Buffer.concat([head, body]);
}

/** Takes whole frames off a buffer of bytes; the rest is kept for later */
export function takeFrames(buf) {
  const out = [];
  while (buf.length >= 5) {
    const kind = String.fromCharCode(buf[0]);
    const len = buf.readUInt32BE(1);
    if (!"JDE".includes(kind) || len > MOST_JSON) throw new SdkError("not a frame");
    if (buf.length < 5 + len) break;
    out.push([kind, buf.subarray(5, 5 + len)]);
    buf = buf.subarray(5 + len);
  }
  return [out, buf];
}

export class Client {
  #sock;
  #buf = Buffer.alloc(0);
  #queue = [];
  #waiting = null;
  #closed = null;

  constructor(sock) {
    this.#sock = sock;
    sock.on("data", (d) => {
      try {
        const [frames, rest] = takeFrames(Buffer.concat([this.#buf, d]));
        this.#buf = rest;
        for (const [kind, body] of frames) this.#queue.push([kind, body]);
      } catch (e) {
        this.#closed = e;
      }
      this.#wake();
    });
    sock.on("close", () => {
      this.#closed ??= new SdkError("the app closed the connection");
      this.#wake();
    });
    sock.on("error", (e) => {
      this.#closed ??= new SdkError(String(e.message));
      this.#wake();
    });
  }

  static async connect(p = defaultPath(), interactive = false) {
    const sock = net.createConnection(p);
    await new Promise((res, rej) => sock.once("connect", res).once("error", rej));
    const c = new Client(sock);
    await c.#call({ version: VERSION, service: "ai", interactive });
    return c;
  }

  close() {
    this.#sock.destroy();
  }

  #wake() {
    const w = this.#waiting;
    this.#waiting = null;
    if (w) w();
  }

  async #answer() {
    while (!this.#queue.length) {
      if (this.#closed) throw this.#closed;
      await new Promise((res) => (this.#waiting = res));
    }
    const [kind, body] = this.#queue.shift();
    if (kind !== "J") throw new SdkError("expected an answer");
    const a = JSON.parse(body.toString("utf8"));
    if (a && typeof a === "object" && a.error) throw new SdkError(String(a.error));
    return a;
  }

  #send(request) {
    this.#sock.write(frame("J", Buffer.from(JSON.stringify(request))));
  }

  async #call(request) {
    this.#send(request);
    return this.#answer();
  }

  async #frame() {
    while (!this.#queue.length) {
      if (this.#closed) throw this.#closed;
      await new Promise((res) => (this.#waiting = res));
    }
    return this.#queue.shift();
  }

  // Events until `done`. The app answers a streaming call with one answer
  // naming the stream, then the events as lines of JSON in data frames up to
  // an end frame
  async *#events(request) {
    this.#send(request);
    const first = await this.#answer();
    if (first && first.stream === "events") {
      let pending = "";
      for (;;) {
        const [kind, body] = await this.#frame();
        if (kind === "E") return;
        if (kind !== "D") throw new SdkError("expected events");
        pending += body.toString("utf8");
        let at;
        while ((at = pending.indexOf("\n")) >= 0) {
          const line = pending.slice(0, at);
          pending = pending.slice(at + 1);
          if (!line) continue;
          const ev = JSON.parse(line);
          yield ev;
          if (ev.type === "done") return;
        }
      }
    }
    let ev = first;
    for (;;) {
      yield ev;
      if (ev.type === "done") return;
      ev = await this.#answer();
    }
  }

  models(task) {
    return this.#call({ do: "ai.models", ...(task ? { task } : {}) });
  }

  chat(messages, { task, route, tools } = {}) {
    const r = { do: "ai.chat", messages, stream: true };
    for (const [k, v] of Object.entries({ task, route, tools })) if (v !== undefined) r[k] = v;
    return this.#events(r);
  }

  embed(texts) {
    return this.#call({ do: "ai.embed", texts });
  }

  contextSearch(query, { services = [], limit = 8 } = {}) {
    return this.#call({ do: "ai.context.search", query, services, limit });
  }

  /** Start an agent session in a folder; its id. `route` is a provider key and model, "<key id>:<model>" */
  async sessionStart(folder, { mode = "ask", route, where = "local" } = {}) {
    const r = { do: "ai.session.start", where, folder, mode };
    if (route !== undefined) r.route = route;
    return (await this.#call(r)).session;
  }

  sessionSend(session, message) {
    return this.#call({ do: "ai.session.send", session, message });
  }

  /** The session's events since the last call (waits up to a second for one): objects with a
   *  `type` (text, tool_call, tool_result, ask, waiting, done, error). An `ask` is answered in the app, never here. */
  async sessionEvents(session) {
    return (await this.#call({ do: "ai.session.events", session })).events;
  }

  sessionStop(session) {
    return this.#call({ do: "ai.session.stop", session });
  }
  // `ai.session.answer` is never offered here: asks are answered in the
  // app's own window, so a program cannot approve its own session.
}
