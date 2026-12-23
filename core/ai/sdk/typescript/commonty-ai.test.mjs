import assert from "node:assert/strict";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { Client, SdkError, frame, takeFrames, MOST_JSON } from "./commonty-ai.mjs";

function fakeApp(script) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "commonty-sdk-"));
  const sock = path.join(dir, "agent.sock");
  const seen = [];
  const server = net.createServer((conn) => {
    let buf = Buffer.alloc(0);
    let step = 0;
    conn.on("data", (d) => {
      const [frames, rest] = takeFrames(Buffer.concat([buf, d]));
      buf = rest;
      for (const [, body] of frames) {
        seen.push(JSON.parse(body.toString()));
        for (const a of script[step++] ?? []) conn.write(frame("J", Buffer.from(JSON.stringify(a))));
      }
    });
  });
  return new Promise((res) => server.listen(sock, () => res({ sock, seen, server })));
}

test("hello names the ai service and chat streams until done", async () => {
  const app = await fakeApp([[{ ok: true }], [{ type: "text", text: "Hi" }, { type: "done" }]]);
  const ai = await Client.connect(app.sock);
  const types = [];
  for await (const ev of ai.chat([{ role: "user", content: "x" }])) types.push(ev.type);
  assert.deepEqual(types, ["text", "done"]);
  assert.deepEqual(app.seen[0], { version: 1, service: "ai", interactive: false });
  assert.equal(app.seen[1].do, "ai.chat");
  ai.close();
  app.server.close();
});

test("a streamed chat is lines in data frames, split anywhere", async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "commonty-sdk-"));
  const sock = path.join(dir, "agent.sock");
  const server = net.createServer((conn) => {
    let buf = Buffer.alloc(0);
    let step = 0;
    conn.on("data", (d) => {
      const [frames, rest] = takeFrames(Buffer.concat([buf, d]));
      buf = rest;
      for (const _ of frames) {
        if (step++ === 0) conn.write(frame("J", Buffer.from('{"ok":true}')));
        else {
          conn.write(frame("J", Buffer.from('{"ok":true,"stream":"events"}')));
          const lines = Buffer.from('{"type":"text","text":"Hi"}\n{"type":"done"}\n');
          conn.write(frame("D", lines.subarray(0, 9)));
          conn.write(frame("D", lines.subarray(9)));
          conn.write(frame("E"));
        }
      }
    });
  });
  await new Promise((res) => server.listen(sock, res));
  const ai = await Client.connect(sock);
  const types = [];
  for await (const ev of ai.chat([{ role: "user", content: "x" }])) types.push(ev.type);
  assert.deepEqual(types, ["text", "done"]);
  ai.close();
  server.close();
});

test("a session is started in a folder and written to", async () => {
  const app = await fakeApp([[{ ok: true }], [{ session: "s1-1" }], [{ ok: true }]]);
  const ai = await Client.connect(app.sock);
  const sid = await ai.sessionStart("/home/x/p", { route: "k1:m" });
  await ai.sessionSend(sid, "go");
  assert.deepEqual(app.seen[1], { do: "ai.session.start", where: "local", folder: "/home/x/p", mode: "ask", route: "k1:m" });
  assert.deepEqual(app.seen[2], { do: "ai.session.send", session: "s1-1", message: "go" });
  ai.close();
  app.server.close();
});

test("an error answer is thrown", async () => {
  const app = await fakeApp([[{ ok: true }], [{ error: "not approved" }]]);
  const ai = await Client.connect(app.sock);
  await assert.rejects(() => ai.models(), SdkError);
  ai.close();
  app.server.close();
});

test("a program cannot answer its own asks", () => {
  assert.equal(typeof Client.prototype.sessionAnswer, "undefined");
});

test("bad frames are refused", () => {
  assert.throws(() => takeFrames(Buffer.from([0x58, 0, 0, 0, 0])), SdkError);
  const big = Buffer.alloc(5);
  big.write("J", 0);
  big.writeUInt32BE(MOST_JSON + 1, 1);
  assert.throws(() => takeFrames(big), SdkError);
});

test("a frame split across reads is held until whole", () => {
  const f = frame("J", Buffer.from('{"a":1}'));
  const [none, rest] = takeFrames(f.subarray(0, 6));
  assert.equal(none.length, 0);
  const [one] = takeFrames(Buffer.concat([rest, f.subarray(6)]));
  assert.equal(one.length, 1);
});
