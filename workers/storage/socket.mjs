// The WebSocket end (RFC 6455, binary messages) of serve.mjs, the storage
// service's stand-in for tests.
const MOST = 32 * 1024 * 1024;

function frame(opcode, payload) {
  const n = payload.length;
  const head = n < 126 ? Buffer.from([0x80 | opcode, n])
    : n < 65536 ? Buffer.from([0x80 | opcode, 126, n >> 8, n & 255])
      : Buffer.concat([Buffer.from([0x80 | opcode, 127]), (() => {
        const b = Buffer.alloc(8);
        b.writeBigUInt64BE(BigInt(n));
        return b;
      })()]);
  return Buffer.concat([head, payload]);
}

// one box's socket: frames in (masked, from the box), frames out
export function socketOn(conn) {
  let buffered = Buffer.alloc(0);
  let parts = [];
  let open = true;
  const socket = {
    upgraded: false,
    send(bytes) {
      if (open) conn.write(frame(2, Buffer.from(bytes)));
    },
    close(code = 1000) {
      if (!socket.upgraded) {
        conn.end('HTTP/1.1 403 Forbidden\r\n\r\n');
        return;
      }
      if (!open) return;
      open = false;
      const b = Buffer.alloc(2);
      b.writeUInt16BE(code);
      conn.end(frame(8, b));
    },
  };
  const gone = () => {
    if (open) open = false;
    socket.onclose?.(1006);
    socket.onclose = null;
  };
  // a box whose process stops sends only the end of its half: the server
  // leaves an upgraded socket half open, and 'close' would wait for a write
  // to fail, with the relay holding a request for the box until then
  conn.on('end', () => {
    conn.end();
    gone();
  });
  conn.on('close', gone);
  conn.on('error', gone);
  conn.on('data', (chunk) => {
    buffered = Buffer.concat([buffered, chunk]);
    for (;;) {
      if (buffered.length < 2) return;
      const fin = buffered[0] & 0x80;
      const opcode = buffered[0] & 0x0f;
      const masked = buffered[1] & 0x80;
      let len = buffered[1] & 0x7f;
      let at = 2;
      if (len === 126) {
        if (buffered.length < 4) return;
        len = buffered.readUInt16BE(2);
        at = 4;
      } else if (len === 127) {
        if (buffered.length < 10) return;
        len = Number(buffered.readBigUInt64BE(2));
        at = 10;
      }
      if (len > MOST) {
        conn.destroy();
        return;
      }
      const mask = masked ? buffered.subarray(at, at + 4) : null;
      if (masked) at += 4;
      if (buffered.length < at + len) return;
      const payload = Buffer.from(buffered.subarray(at, at + len));
      buffered = buffered.subarray(at + len);
      if (mask) for (let i = 0; i < payload.length; i += 1) payload[i] ^= mask[i & 3];
      if (opcode === 8) {
        socket.close(1000);
        return;
      }
      if (opcode === 9) {
        if (open) conn.write(frame(10, payload));
        continue;
      }
      if (opcode === 10) continue;
      parts.push(payload);
      if (fin) {
        const whole = Buffer.concat(parts);
        parts = [];
        if (opcode !== 1) socket.onmessage?.(whole.buffer.slice(whole.byteOffset, whole.byteOffset + whole.length));
      }
    }
  });
  return socket;
}
