#!/usr/bin/env python3
# The image build's network (docs/design/ci.md, Runner images). The
# provisioning VM resolves every name to one address, which QEMU forwards
# here, so GitHub's install scripts run unchanged:
#   record <dir>      each request goes to the real host; request and
#                     response are kept (flows.jsonl, blobs/<sha256>)
#   replay <index>    answers only from the recorded responses, each body
#                     found by its SHA-256 in the --blobs directories; any
#                     other request is a miss: logged, answered 404, and the
#                     stage fails (--misses)
# TLS: a CA made in memory at start whose key is never written; only its
# certificate goes to the guest, which drops it again when the stage ends.
import argparse
import datetime
import gzip
import hashlib
import http.client
import ipaddress
import json
import os
import re
import shutil
import signal
import socket
import socketserver
import ssl
import sys
import tempfile
import threading
import time

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID

HOP = {"connection", "keep-alive", "proxy-connection", "proxy-authorization", "te", "trailer",
       "transfer-encoding", "upgrade"}
CHUNK = 1 << 20


def log(*a):
    print("replay:", *a, file=sys.stderr, flush=True)


class Certs:
    def __init__(self, ca_out, now):
        self.key = ec.generate_private_key(ec.SECP256R1())
        name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "Commonty image build (temporary)")])
        self.start = datetime.datetime.fromtimestamp(now, datetime.timezone.utc) - datetime.timedelta(days=30)
        self.end = self.start + datetime.timedelta(days=395)
        pub = self.key.public_key()
        self.ca = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(pub)
                   .serial_number(x509.random_serial_number())
                   .not_valid_before(self.start).not_valid_after(self.end)
                   .add_extension(x509.BasicConstraints(ca=True, path_length=0), critical=True)
                   .add_extension(x509.KeyUsage(True, False, False, False, False, True, True, False, False), critical=True)
                   .add_extension(x509.SubjectKeyIdentifier.from_public_key(pub), critical=False)
                   .sign(self.key, hashes.SHA256()))
        with open(ca_out, "wb") as f:
            f.write(self.ca.public_bytes(serialization.Encoding.PEM))
        # leaf keys and certificates live only in a private directory removed at exit
        self.dir = tempfile.mkdtemp(prefix="replay-leaves-")
        os.chmod(self.dir, 0o700)
        self.leaf = ec.generate_private_key(ec.SECP256R1())
        self.leaf_path = os.path.join(self.dir, "leaf.key")
        with open(os.open(self.leaf_path, os.O_WRONLY | os.O_CREAT, 0o600), "wb") as f:
            f.write(self.leaf.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                            serialization.NoEncryption()))
        self.contexts = {}
        self.lock = threading.Lock()

    def context(self, host):
        host = (host or "localhost").lower().rstrip(".")
        with self.lock:
            if host in self.contexts:
                return self.contexts[host]
            try:
                alt = x509.IPAddress(ipaddress.ip_address(host))
            except ValueError:
                alt = x509.DNSName(host)
            cert = (x509.CertificateBuilder()
                    .subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, host[:64])]))
                    .issuer_name(self.ca.subject).public_key(self.leaf.public_key())
                    .serial_number(x509.random_serial_number())
                    .not_valid_before(self.start).not_valid_after(self.end)
                    .add_extension(x509.SubjectAlternativeName([alt]), critical=False)
                    .add_extension(x509.BasicConstraints(ca=False, path_length=None), critical=True)
                    .add_extension(x509.ExtendedKeyUsage([ExtendedKeyUsageOID.SERVER_AUTH]), critical=False)
                    .add_extension(x509.AuthorityKeyIdentifier.from_issuer_public_key(self.key.public_key()), critical=False)
                    .sign(self.key, hashes.SHA256()))
            path = os.path.join(self.dir, hashlib.sha256(host.encode()).hexdigest() + ".pem")
            with open(path, "wb") as f:
                f.write(cert.public_bytes(serialization.Encoding.PEM))
                f.write(self.ca.public_bytes(serialization.Encoding.PEM))
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.set_alpn_protocols(["http/1.1"])
            ctx.load_cert_chain(path, self.leaf_path)
            self.contexts[host] = ctx
            return ctx

    def server_context(self):
        base = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        base.set_alpn_protocols(["http/1.1"])
        base.load_cert_chain(*self._default())

        def sni(sock, name, _):
            sock.context = self.context(name)
            sock.commonty_sni = name
        base.sni_callback = sni
        return base

    def _default(self):
        self.context("localhost")
        return os.path.join(self.dir, hashlib.sha256(b"localhost").hexdigest() + ".pem"), self.leaf_path


def read_body(rf, headers):
    if headers.get("transfer-encoding", "").lower() == "chunked":
        out = bytearray()
        while True:
            size = int(rf.readline(1024).split(b";")[0].strip() or b"0", 16)
            if size == 0:
                while rf.readline(65537) not in (b"\r\n", b"\n", b""):
                    pass
                return bytes(out)
            out += rf.read(size)
            rf.readline(1024)
    n = int(headers.get("content-length", "0") or 0)
    return rf.read(n) if n else b""


def loose(key):
    head, _, query = key.partition("?")
    return head + ("?" + re.sub(r"\d{9,}", "#", query) if query else "")


def key_of(method, url, body):
    return f"{method} {url}" + (f" {hashlib.sha256(body).hexdigest()}" if body else "")


class Recorder:
    def __init__(self, root):
        self.root = root
        os.makedirs(os.path.join(root, "blobs"), exist_ok=True)
        os.makedirs(os.path.join(root, "tmp"), exist_ok=True)
        self.flows = open(os.path.join(root, "flows.jsonl"), "a")
        self.lock = threading.Lock()
        self.seq = 0
        self.verify = ssl.create_default_context()

    def blob(self, data):
        h = hashlib.sha256(data).hexdigest()
        p = os.path.join(self.root, "blobs", h)
        if not os.path.exists(p):
            with open(p + ".tmp", "wb") as f:
                f.write(data)
            os.replace(p + ".tmp", p)
        return h

    def handle(self, ex, upstreams):
        scheme, host, port = ex["scheme"], ex["hostname"], ex["port"]
        k = (scheme, host, port)
        for attempt in (0, 1):
            conn = upstreams.get(k)
            if conn is None:
                if scheme == "https":
                    conn = http.client.HTTPSConnection(host, port, timeout=600, context=self.verify)
                else:
                    conn = http.client.HTTPConnection(host, port, timeout=600)
                upstreams[k] = conn
            try:
                conn.putrequest(ex["method"], ex["target"], skip_host=True, skip_accept_encoding=True)
                for name, value in ex["headers"]:
                    if name.lower() not in HOP and name.lower() != "content-length":
                        conn.putheader(name, value)
                if ex["body"] or ex["method"] in ("POST", "PUT", "PATCH"):
                    conn.putheader("Content-Length", str(len(ex["body"])))
                conn.endheaders(ex["body"] or None)
                resp = conn.getresponse()
                break
            except (http.client.RemoteDisconnected, BrokenPipeError, ConnectionResetError,
                    http.client.CannotSendRequest, http.client.ResponseNotReady):
                conn.close()
                upstreams.pop(k, None)
                if attempt:
                    raise
        return resp

    def exchange(self, ex, out, upstreams):
        try:
            resp = self.handle(ex, upstreams)
        except Exception as e:
            log("upstream error", ex["url"], repr(e))
            stale = upstreams.pop((ex["scheme"], ex["hostname"], ex["port"]), None)
            if stale:
                stale.close()
            send_head(out, 502, "Bad Gateway", [], 0)
            self.note(ex, 0, repr(e), [], None, 0)
            return
        headers = [(n, v) for n, v in resp.getheaders() if n.lower() not in HOP]
        bodyless = ex["method"] == "HEAD" or resp.status in (204, 304) or 100 <= resp.status < 200
        h = hashlib.sha256()
        size = 0
        fd, tmp = tempfile.mkstemp(dir=os.path.join(self.root, "tmp"))
        length = resp.getheader("content-length")
        # a body of known length goes on to the client as it comes; one of
        # unknown length is kept whole first and sent with its length, as
        # the replay sends it (gpg's dirmngr fails on the chunks otherwise)
        streamed = length is not None or bodyless
        head = [(n, v) for n, v in headers if n.lower() != "content-length" or bodyless]
        if not bodyless and length is not None:
            head.append(("Content-Length", length))
        if streamed:
            send_head(out, resp.status, resp.reason, head, None)
        with os.fdopen(fd, "wb") as f:
            while not bodyless:
                data = resp.read(CHUNK)
                if not data:
                    break
                f.write(data)
                h.update(data)
                size += len(data)
                if streamed:
                    out.write(data)
        if bodyless:
            resp.read()
        if not streamed:
            send_head(out, resp.status, resp.reason, head + [("Content-Length", str(size))], None)
            with open(tmp, "rb") as f:
                shutil.copyfileobj(f, out, CHUNK)
        out.flush()
        sha = None
        if not bodyless:
            sha = h.hexdigest()
            dest = os.path.join(self.root, "blobs", sha)
            if os.path.exists(dest):
                os.unlink(tmp)
            else:
                os.replace(tmp, dest)
        else:
            os.unlink(tmp)
        if resp.getheader("connection", "").lower() == "close":
            upstreams.pop((ex["scheme"], ex["hostname"], ex["port"]), None)
        self.note(ex, resp.status, resp.reason, headers, sha, size)

    def note(self, ex, status, reason, headers, sha, size):
        with self.lock:
            self.seq += 1
            self.flows.write(json.dumps({
                "seq": self.seq, "time": time.time(), "key": ex["key"], "method": ex["method"], "url": ex["url"],
                "request_headers": ex["headers"], "request_body": self.blob(ex["body"]) if ex["body"] else None,
                "status": status, "reason": reason, "headers": headers, "body": sha, "size": size,
            }) + "\n")
            self.flows.flush()


class Replayer:
    def __init__(self, index, blobs, misses):
        with open(index) as f:
            self.index = json.load(f)
        self.blobs = blobs
        self.misses = misses
        # a query that carries the clock (?ts=<epoch>) is asked again with
        # another time: such requests match with their long numbers masked
        self.loose = {}
        for key, responses in self.index.items():
            self.loose.setdefault(loose(key), responses)
        self.seen = {}
        self.lock = threading.Lock()

    def path(self, sha):
        for d in self.blobs:
            p = os.path.join(d, sha)
            if os.path.exists(p):
                return p
        raise FileNotFoundError(sha)

    # An OData page past the end of what was recorded (PowerShellGet asks for
    # pages ahead of the one it reads, so which it asks for depends on
    # timing): when the same query's page at a lower $skip was recorded
    # empty, every later page is empty too, and that answer is given
    def past_end(self, key):
        m = re.search(r"([?&]\$skip=)(\d+)(&|$)", key)
        if not m:
            return None
        skip = int(m.group(2))
        for other, responses in self.index.items():
            o = re.search(r"([?&]\$skip=)(\d+)(&|$)", other)
            if not o or int(o.group(2)) >= skip or other[:o.start(2)] + other[o.end(2):] != key[:m.start(2)] + key[m.end(2):]:
                continue
            for r in responses:
                if r["status"] == 200 and r["body"] and self.empty_feed(r["body"]):
                    return r
        return None

    def empty_feed(self, sha):
        try:
            with open(self.path(sha), "rb") as f:
                data = f.read()
        except FileNotFoundError:
            return False
        if data[:2] == b"\x1f\x8b":
            data = gzip.decompress(data)
        return data.lstrip().startswith(b"<?xml") and b"<feed" in data and b"<entry" not in data

    def exchange(self, ex, out, _):
        responses = self.index.get(ex["key"]) or self.loose.get(loose(ex["key"]))
        if not responses:
            empty = self.past_end(ex["key"])
            if empty:
                log("PAST THE END", ex["key"])
                responses = [empty]
        if not responses:
            log("MISS", ex["key"])
            with self.lock, open(self.misses, "a") as f:
                f.write(ex["key"] + "\n")
            send_head(out, 404, "Not Recorded", [("Content-Length", "0")], None)
            out.flush()
            return
        with self.lock:
            i = self.seen.get(ex["key"], 0)
            self.seen[ex["key"]] = i + 1
        r = responses[min(i, len(responses) - 1)]
        if r["status"] == 0:
            send_head(out, 502, "Bad Gateway", [("Content-Length", "0")], None)
            out.flush()
            return
        bodyless = ex["method"] == "HEAD" or r["body"] is None
        headers = [(n, v) for n, v in r["headers"] if bodyless or n.lower() != "content-length"]
        if bodyless:
            send_head(out, r["status"], r["reason"], headers, None)
        else:
            p = self.path(r["body"])
            headers.append(("Content-Length", str(os.path.getsize(p))))
            send_head(out, r["status"], r["reason"], headers, None)
            with open(p, "rb") as f:
                shutil.copyfileobj(f, out, CHUNK)
        out.flush()


def send_head(out, status, reason, headers, length, chunked=False):
    lines = [f"HTTP/1.1 {status} {reason}"]
    lines += [f"{n}: {v}" for n, v in headers]
    if length is not None:
        lines.append(f"Content-Length: {length}")
    if chunked:
        lines.append("Transfer-Encoding: chunked")
    out.write(("\r\n".join(lines) + "\r\n\r\n").encode("latin1"))


def serve(conn, scheme, port, backend):
    rf = conn.makefile("rb", buffering=CHUNK)
    out = conn.makefile("wb", buffering=CHUNK)
    sni = getattr(conn, "commonty_sni", None)
    upstreams = {}
    try:
        while True:
            line = rf.readline(65537)
            if not line:
                return
            if line in (b"\r\n", b"\n"):
                continue
            method, target, version = line.decode("latin1").rstrip("\r\n").split(" ", 2)
            pairs = []
            while True:
                h = rf.readline(65537)
                if h in (b"\r\n", b"\n", b""):
                    break
                n, v = h.decode("latin1").split(":", 1)
                pairs.append((n.strip(), v.strip()))
            headers = {n.lower(): v for n, v in pairs}
            if headers.get("expect", "").lower() == "100-continue":
                out.write(b"HTTP/1.1 100 Continue\r\n\r\n")
                out.flush()
            body = read_body(rf, headers)
            host = (headers.get("host") or sni or "").lower()
            hostname, _, p = host.partition(":") if not host.startswith("[") else (host, "", "")
            hostport = int(p) if p else port
            default = 443 if scheme == "https" else 80
            # QEMU forwards the guest's port to ours: the URL keeps the guest's
            url = f"{scheme}://{hostname}{'' if hostport == default else ':' + str(hostport)}{target}"
            ex = {"version": version, "scheme": scheme, "hostname": hostname, "port": hostport, "method": method, "target": target,
                  "headers": pairs, "body": body, "url": url, "key": key_of(method, url, body)}
            backend.exchange(ex, out, upstreams)
            if version == "HTTP/1.0" or headers.get("connection", "").lower() == "close":
                return
    except (ConnectionError, ssl.SSLError, ValueError, OSError) as e:
        if not isinstance(e, (BrokenPipeError, ConnectionResetError)):
            log("connection ended:", repr(e))
    finally:
        for c in upstreams.values():
            c.close()
        try:
            out.close()
            conn.close()
        except OSError:
            pass


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True
    allow_reuse_address = True
    request_queue_size = 128


def listener(address, scheme, guest_port, backend, tls):
    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            conn = self.request
            if tls is not None:
                try:
                    conn = tls.wrap_socket(conn, server_side=True)
                except (ssl.SSLError, OSError) as e:
                    log("TLS handshake failed:", repr(e))
                    return
            serve(conn, scheme, guest_port, backend)
    host, port = address.rsplit(":", 1)
    s = Server((host, int(port)), Handler)
    threading.Thread(target=s.serve_forever, daemon=True).start()
    return s


def main():
    a = argparse.ArgumentParser()
    a.add_argument("mode", choices=["record", "replay"])
    a.add_argument("where", help="record: the recording directory; replay: the index")
    a.add_argument("--blobs", action="append", default=[])
    a.add_argument("--misses", default="misses.txt")
    a.add_argument("--ca", required=True, help="where to write the CA certificate")
    a.add_argument("--https", default="127.0.0.1:8443")
    a.add_argument("--http", default="127.0.0.1:8080")
    a.add_argument("--time", type=float, default=None, help="the guest's clock (certificate validity)")
    a.add_argument("--ready", help="a file written once listening")
    o = a.parse_args()
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    certs = Certs(o.ca, o.time or time.time())
    try:
        backend = Recorder(o.where) if o.mode == "record" else Replayer(o.where, o.blobs, o.misses)
        listener(o.https, "https", 443, backend, certs.server_context())
        listener(o.http, "http", 80, backend, None)
        if o.ready:
            open(o.ready, "w").close()
        log(o.mode, "listening on", o.https, o.http)
        threading.Event().wait()
    finally:
        shutil.rmtree(certs.dir, ignore_errors=True)


if __name__ == "__main__":
    main()
