# The video check's server: files with byte ranges, as the app's photo:
# scheme answers them, and one POST of the page's results.
#   serve.py <folder> <port> <results file>
import http.server, os, re, sys, time

root, port, results = sys.argv[1], int(sys.argv[2]), sys.argv[3]

class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k): super().__init__(*a, directory=root, **k)
    def log_message(self, *a): pass
    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        with open(results + ".part", "wb") as f: f.write(body)
        os.rename(results + ".part", results)
        self.send_response(204); self.end_headers()
    def do_GET(self):
        if self.path.startswith("/photo/"): # a small picture, as slow as one that is drawn first
            time.sleep(0.1)
            data = b'<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="green"/></svg>'
            self.send_response(200); self.send_header("Content-Type", "image/svg+xml"); self.send_header("Content-Length", str(len(data))); self.end_headers()
            self.wfile.write(data)
            return
        m = re.fullmatch(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        path = self.translate_path(self.path)
        if not m or not os.path.isfile(path): return super().do_GET()
        size = os.path.getsize(path)
        start = int(m[1])
        end = min(int(m[2]) if m[2] else size - 1, size - 1, start + (4 << 20) - 1)
        if start >= size: self.send_response(416); self.end_headers(); return
        with open(path, "rb") as f: f.seek(start); data = f.read(end - start + 1)
        self.send_response(206)
        self.send_header("Content-Type", "video/mp4")
        self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
