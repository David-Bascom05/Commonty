import json
import os
import socket
import tempfile
import threading
import unittest

import commonty_ai as sdk


def serve(path, script):
    """A fake app: answers each request with the next scripted list of answers"""
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(path)
    srv.listen(1)
    seen = []

    def run():
        conn, _ = srv.accept()
        with conn:
            for answers in script:
                kind, body = sdk.read_frame(conn)
                assert kind == b"J"
                seen.append(json.loads(body))
                for a in answers:
                    sdk.write_frame(conn, b"J", json.dumps(a).encode())
        srv.close()

    t = threading.Thread(target=run)
    t.start()
    return t, seen


class Tests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.path = os.path.join(self.dir, "agent.sock")

    def test_hello_names_the_ai_service_and_chat_streams_until_done(self):
        t, seen = serve(self.path, [[{"ok": True}], [{"type": "text", "text": "Hi"}, {"type": "done"}]])
        with sdk.Client(self.path) as ai:
            events = list(ai.chat([{"role": "user", "content": "x"}]))
        t.join()
        self.assertEqual(seen[0], {"version": 1, "service": "ai", "interactive": False})
        self.assertEqual(seen[1]["do"], "ai.chat")
        self.assertEqual([e["type"] for e in events], ["text", "done"])

    def test_a_streamed_chat_is_lines_in_data_frames_split_anywhere(self):
        srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        srv.bind(self.path)
        srv.listen(1)

        def run():
            conn, _ = srv.accept()
            with conn:
                sdk.read_frame(conn)
                sdk.write_frame(conn, b"J", b'{"ok":true}')
                sdk.read_frame(conn)
                sdk.write_frame(conn, b"J", b'{"ok":true,"stream":"events"}')
                lines = b'{"type":"text","text":"Hi"}\n{"type":"done"}\n'
                sdk.write_frame(conn, b"D", lines[:10])
                sdk.write_frame(conn, b"D", lines[10:])
                sdk.write_frame(conn, b"E")

        t = threading.Thread(target=run)
        t.start()
        with sdk.Client(self.path) as ai:
            types = [e["type"] for e in ai.chat([{"role": "user", "content": "x"}])]
        t.join()
        srv.close()
        self.assertEqual(types, ["text", "done"])

    def test_a_session_is_started_in_a_folder_and_written_to(self):
        t, seen = serve(self.path, [[{"ok": True}], [{"session": "s1-1"}], [{"ok": True}]])
        with sdk.Client(self.path) as ai:
            sid = ai.session_start("/home/x/p", route="k1:m")
            ai.session_send(sid, "go")
        t.join()
        self.assertEqual(seen[1], {"do": "ai.session.start", "where": "local", "folder": "/home/x/p", "mode": "ask", "route": "k1:m"})
        self.assertEqual(seen[2], {"do": "ai.session.send", "session": "s1-1", "message": "go"})

    def test_an_error_answer_is_raised(self):
        t, _ = serve(self.path, [[{"ok": True}], [{"error": "not approved"}]])
        with sdk.Client(self.path) as ai:
            with self.assertRaises(sdk.Error):
                ai.models()
        t.join()

    def test_a_program_cannot_answer_its_own_asks(self):
        self.assertFalse(hasattr(sdk.Client, "session_answer"))

    def test_bad_frames_are_refused(self):
        a, b = socket.socketpair()
        b.sendall(b"X" + (0).to_bytes(4, "big"))
        with self.assertRaises(sdk.Error):
            sdk.read_frame(a)
        b.sendall(b"J" + (sdk.MOST_JSON + 1).to_bytes(4, "big"))
        with self.assertRaises(sdk.Error):
            sdk.read_frame(a)


if __name__ == "__main__":
    unittest.main()
