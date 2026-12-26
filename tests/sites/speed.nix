# A site on a box behind a home line (docs/design/sites.md, Speed). `edge`
# stands in for Cloudflare: it ends TLS, speaks HTTP/2, keeps connections to
# the box open as a tunnel does, and keeps hashed files. No Cloudflare is
# reached, so its own speed is not in the numbers.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  site = pkgs.callPackage ../../core/sites/package.nix { testing = true; };
  # a page as a framework makes one: text that compresses as code does, and
  # six pictures that do not
  folder = pkgs.runCommand "site" { nativeBuildInputs = [ pkgs.python3 ]; } ''
    python3 - <<'E'
    import os, random
    r = random.Random(1)
    out = os.environ["out"]
    os.makedirs(out + "/assets")
    words = ["".join(r.choice("abcdefghijklmnoprstu") for _ in range(r.randint(2, 9))) for _ in range(3000)]
    def text(size):
        t = ""
        while len(t) < size:
            t += r.choice(words) + r.choice([" ", "(", "){", ";", "=", ".", "\n"])
        return t[:size]
    names = ["assets/style.1f2e.css", "assets/app.3c4d.js"] + [f"assets/p{n}.5a6b.webp" for n in range(6)]
    open(out + "/index.html", "w").write("<!doctype html>" + f"<link rel=stylesheet href=/{names[0]}><script src=/{names[1]}></script>" + "".join(f"<img src=/{n}>" for n in names[2:]) + "<p>" + text(30_000).replace("<", ""))
    open(out + "/" + names[0], "w").write(text(60_000))
    open(out + "/" + names[1], "w").write(text(300_000))
    for n in names[2:]:
        open(out + "/" + n, "wb").write(r.randbytes(60_000))
    E
  '';
  cert = pkgs.runCommand "cert" { nativeBuildInputs = [ pkgs.openssl ]; } ''
    mkdir $out
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 36500 \
      -subj /CN=site--test.test -keyout $out/key.pem -out $out/cert.pem
  '';
  serve = port: more: {
    wantedBy = [ "multi-user.target" ];
    after = [ "network.target" ];
    serviceConfig.ExecStart = "${site}/bin/commonty-test-site ${folder} 0.0.0.0:${toString port} ${more}";
  };
  # one server for each way of serving: compressed ahead or not, and the edge
  # keeping hashed files or not
  door = port: upstream: keeps: {
    listen = [
      {
        addr = "0.0.0.0";
        inherit port;
        ssl = true;
      }
    ];
    onlySSL = true;
    http2 = true;
    sslCertificate = "${cert}/cert.pem";
    sslCertificateKey = "${cert}/key.pem";
    locations."/" = {
      proxyPass = "http://${upstream}";
      extraConfig = ''
        proxy_http_version 1.1;
        proxy_set_header Connection "";
        proxy_set_header Host site--test.test;
        proxy_set_header Accept-Encoding gzip;
        ${lib.optionalString keeps "proxy_cache edge;"}
      '';
    };
  };
in
{
  nodes = {
    box = {
      networking.firewall.enable = false;
      systemd.services.site = serve 8000 "";
      systemd.services.site-plain = serve 8001 "plain";
    };
    edge = {
      networking.firewall.enable = false;
      services.nginx = {
        enable = true;
        appendHttpConfig = "proxy_cache_path /var/cache/nginx/edge keys_zone=edge:1m;";
        upstreams = {
          small.servers."box:8000" = { };
          small.extraConfig = "keepalive 16;";
          plain.servers."box:8001" = { };
          plain.extraConfig = "keepalive 16;";
        };
        virtualHosts = {
          a = door 4430 "small" false;
          b = door 4431 "plain" false;
          c = door 4432 "small" true;
        };
      };
    };
    # nghttp asks for a page and then for what it names, over one connection
    visitor.environment.systemPackages = [
      pkgs.curl
      (pkgs.nghttp2.override { enableGetAssets = true; })
    ];
  };
}
