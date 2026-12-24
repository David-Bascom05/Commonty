"""Commonty SDK for Python (docs/design/ai.md, Commonty SDK). No dependencies.

Speaks the agent socket's frames (docs/design/agent.md): one byte for the
kind (J, D, E), four for the length, then the bytes. A connection starts with
`hello`, then carries requests for the `ai` service only. The program is
identified by the kernel and approved once in the app: there is no key.

    with Client() as ai:
        for ev in ai.chat([{"role": "user", "content": "Hello"}]):
            if ev["type"] == "text":
                print(ev["text"], end="")
"""
import json
import os
import socket
import struct

VERSION = 1
MOST_JSON = 256 * 1024 * 64


class Error(Exception):
    pass


def default_path():
    run = os.environ.get("XDG_RUNTIME_DIR")
    if not run:
        raise Error("no agent socket on this system")
    return os.path.join(run, "commonty", "agent.sock")


def _read(sock, n):
    out = b""
    while len(out) < n:
        piece = sock.recv(n - len(out))
        if not piece:
            raise Error("the app closed the connection")
        out += piece
    return out


def write_frame(sock, kind, body=b""):
    sock.sendall(kind + struct.pack(">I", len(body)) + body)


def read_frame(sock):
    head = _read(sock, 5)
    kind, (length,) = head[:1], struct.unpack(">I", head[1:])
    if kind not in (b"J", b"D", b"E") or length > MOST_JSON:
        raise Error("not a frame")
    return kind, _read(sock, length)


class Client:
    def __init__(self, path=None, interactive=False):
        self._sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._sock.connect(path or default_path())
        self._call({"version": VERSION, "service": "ai", "interactive": interactive})

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()

    def close(self):
        self._sock.close()

    def _send(self, request):
        write_frame(self._sock, b"J", json.dumps(request).encode())

    def _answer(self):
        kind, body = read_frame(self._sock)
        if kind != b"J":
            raise Error("expected an answer")
        a = json.loads(body)
        if isinstance(a, dict) and a.get("error"):
            raise Error(str(a["error"]))
        return a

    def _call(self, request):
        self._send(request)
        return self._answer()

    def _events(self, request):
        """Events until `done`; each is a dict with a `type`. The app answers a
        streaming call with one answer naming the stream, then the events as
        lines of JSON in data frames up to an end frame"""
        self._send(request)
        first = self._answer()
        if isinstance(first, dict) and first.get("stream") == "events":
            pending = b""
            while True:
                kind, body = read_frame(self._sock)
                if kind == b"E":
                    break
                if kind != b"D":
                    raise Error("expected events")
                pending += body
                while b"\n" in pending:
                    line, pending = pending.split(b"\n", 1)
                    if line:
                        ev = json.loads(line)
                        yield ev
                        if ev.get("type") == "done":
                            return
            return
        yield first
        while first.get("type") != "done":
            first = self._answer()
            yield first

    def models(self, task=None):
        return self._call({"do": "ai.models", **({"task": task} if task else {})})

    def chat(self, messages, task=None, route=None, tools=None):
        r = {"do": "ai.chat", "messages": messages, "stream": True}
        for k, v in (("task", task), ("route", route), ("tools", tools)):
            if v is not None:
                r[k] = v
        return self._events(r)

    def embed(self, texts):
        return self._call({"do": "ai.embed", "texts": texts})

    def context_search(self, query, services=None, limit=8):
        return self._call({"do": "ai.context.search", "query": query, "services": services or [], "limit": limit})

    def session_start(self, folder, mode="ask", route=None, where="local"):
        """Start an agent session in a folder; its id comes back. `route` is a
        provider key and model, "<key id>:<model>"."""
        r = {"do": "ai.session.start", "where": where, "folder": folder, "mode": mode}
        if route is not None:
            r["route"] = route
        return self._call(r)["session"]

    def session_send(self, session, message):
        return self._call({"do": "ai.session.send", "session": session, "message": message})

    def session_events(self, session):
        """The session's events since the last call (waits up to a second for
        one): dicts with a `type` (text, tool_call, tool_result, ask, waiting,
        done, error). An `ask` is answered in the app, never here."""
        return self._call({"do": "ai.session.events", "session": session})["events"]

    def session_stop(self, session):
        return self._call({"do": "ai.session.stop", "session": session})

    # `ai.session.answer` is never offered here: asks are answered in the
    # app's own window, so a program cannot approve its own session.
