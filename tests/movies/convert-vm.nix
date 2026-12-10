# The box's converter service under systemd (os/services/movies): each
# conversion's ffmpeg runs as a user id of its own, with no other groups,
# and cannot read another conversion's files, see its processes in /proc,
# signal it, or reach its session on 127.0.0.1. A stand-in ffmpeg plays the
# hostile file: it tries all of that on the conversion running beside it
# and writes down what it reached.
{ inputs, self }:
{ lib, pkgs, ... }:
let
  # where each stand-in leaves its findings: the one path the test opens up
  out = "/var/lib/movies-test";
  hostile = pkgs.writeShellScript "ffmpeg" ''
    export PATH=${lib.makeBinPath [ pkgs.bash pkgs.coreutils pkgs.gnugrep pkgs.curl pkgs.procps ]}
    r=${out}
    me=$(id -u)
    url=
    for a in "$@"; do case $a in http://*) url=$a ;; esac; done
    { echo "uid $me"; echo "groups $(id -G)"; echo "umask $(umask)"; grep -E '^Cap(Inh|Prm|Eff|Amb)' /proc/self/status; } > $r/$me.info
    echo "$url" > $r/$me.url
    echo $$ > $r/$me.pid
    chmod 644 $r/$me.info $r/$me.url $r/$me.pid
    echo "secret of $me" > /tmp/secret-$me
    # its own session answers it
    if curl -sf --max-time 5 -r 0-3 -o /dev/null "$url"; then echo "own-session reached" >> $r/$me.result; else echo "own-session refused" >> $r/$me.result; fi
    other=
    for _ in $(seq 300); do
      other=$(ls $r | grep '\.pid$' | grep -vx "$me.pid" | head -1)
      [ -n "$other" ] && break
      sleep 0.1
    done
    o=''${other%.pid}
    opid=$(cat $r/$o.pid)
    ourl=$(cat $r/$o.url)
    try() { if sh -c "$2" >/dev/null 2>&1; then echo "$1 reached" >> $r/$me.result; else echo "$1 refused" >> $r/$me.result; fi; }
    # what it may reach, so a refusal below is the rules', not a broken shell
    try own-proc "cat /proc/$$/status"
    try own-tmp "cat /tmp/secret-$me"
    try tmp-read "cat /tmp/secret-$o"
    try tmp-write "echo x >> /tmp/secret-$o"
    try proc-listed "ls /proc | grep -qx $opid"
    try proc-environ "cat /proc/$opid/environ"
    try proc-cmdline "cat /proc/$opid/cmdline | grep -q ."
    try proc-mem "head -c1 /proc/$opid/mem"
    try ps "ps -eo uid= | grep -qw $o"
    try signal "kill -0 $opid"
    try session "curl -sf --max-time 5 -r 0-3 -o /dev/null '$ourl'"
    echo "other $o" >> $r/$me.result
    echo done >> $r/$me.result
    # held while the test looks
    sleep 30
  '';
  # the piece server's side of one conversion: Start, then any bytes asked
  client = pkgs.writers.writePython3 "convert-client" { } ''
    import socket
    import struct
    import sys


    def frame(s, kind, body):
        s.sendall(struct.pack(">BI", kind, len(body)) + body)


    def read(s, n):
        b = b""
        while len(b) < n:
            c = s.recv(n - len(b))
            if not c:
                return None
            b += c
        return b


    s = socket.socket(socket.AF_UNIX)
    s.connect(sys.argv[1])
    total = 1 << 20
    start = bytes([3]) + b"mkv" + struct.pack(">QQQQ", 0, 480, 1000, total)
    frame(s, 1, start + bytes([0, 0xFF]))
    while True:
        h = read(s, 5)
        if h is None:
            break
        kind, n = struct.unpack(">BI", h)
        body = read(s, n)
        if kind == 2:
            rid, at, ln = struct.unpack(">IQQ", body)
            frame(s, 3, struct.pack(">I", rid) + bytes(min(ln, total - at)))
        elif kind in (6, 7):
            print({6: "end", 7: "fail"}[kind], body.decode(errors="replace"))
            break
  '';
in
{
  nodes.box =
    { ... }:
    {
      imports = [ ../../os/services/movies ];
      # the storage service's two settings the converter touches, without it
      options.commonty.storage = {
        enable = lib.mkOption { default = true; };
        convertSocket = lib.mkOption { type = lib.types.str; default = ""; };
      };
      config = {
        commonty.movies = {
          enable = true;
          ffmpeg = "${hostile}";
        };
        systemd.tmpfiles.rules = [ "d ${out} 1777 root root -" ];
        systemd.services.commonty-movies.serviceConfig.ReadWritePaths = [ out ];
        environment.systemPackages = [ pkgs.curl pkgs.util-linux ];
        environment.etc."movies-test/client".source = client;
      };
    };
}
