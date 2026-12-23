import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { connect } from 'node:net';
import test from 'node:test';
import { socketOn } from './socket.mjs';

// Cloudflare says at once that a box's socket closed; the stand-in must too,
// or a request for a stopped box waits out the relay's whole minute
test("a box that stops is gone at once", async (t) => {
  const server = createServer();
  const closed = new Promise((resolve) => {
    server.on('upgrade', (_request, conn) => {
      const socket = socketOn(conn);
      socket.upgraded = true;
      socket.onclose = resolve;
      conn.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n');
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  t.after(() => server.close());
  const box = connect(server.address().port, '127.0.0.1');
  box.write('GET / HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n');
  // the box's process stops once it is connected: the kernel closes its socket
  box.once('data', () => box.destroy());
  const late = new Promise((resolve) => setTimeout(resolve, 5000, 'still connected').unref());
  assert.equal(await Promise.race([closed, late]), 1006);
});
