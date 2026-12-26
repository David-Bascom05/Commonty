"""The library's three calls, without a model: it refuses what is not one, with a reason."""
import ctypes, sys, tempfile, os
L = ctypes.CDLL(sys.argv[1])
L.commonty_listen_open.restype = ctypes.c_void_p
L.commonty_listen_open.argtypes = [ctypes.c_char_p] * 4 + [ctypes.c_char_p, ctypes.c_size_t]
why = ctypes.create_string_buffer(512)
# a file that is not a model, and one that is not there
with tempfile.NamedTemporaryFile() as f:
    f.write(b"this is not a network")
    f.flush()
    for names in ([f.name] * 4, [b"/nonexistent/a"] * 4):
        names = [n if isinstance(n, bytes) else n.encode() for n in names]
        m = L.commonty_listen_open(*names, why, 512)
        assert not m, "a file that is not a model was opened"
        assert why.value, "no reason given"
print("ok:", why.value.decode()[:80])
