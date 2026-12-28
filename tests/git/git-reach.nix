# The box's git service as a box runs it (os/services/git), beside the real
# storage service: what a device pushes is cloned from it, and it sees only
# what it serves. `git-reach` is a
# program under the git service's own settings, `git-open` the same one with
# the settings under test left out, so the test knows its checks can fail.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  packages = self.packages.${pkgs.stdenv.hostPlatform.system};
  key = "/var/lib/storage-key/box.key";
  # asks the box's store one thing over its socket (retention_rpc.rs) and says
  # as the probe does whether it was refused; any other error fails the test
  ask = pkgs.writers.writePython3 "ask-store" { flakeIgnore = [ "E501" ]; } ''
    import json
    import socket
    import struct
    import sys

    s = socket.socket(socket.AF_UNIX)
    s.connect("/run/commonty-retention/store.sock")
    head = json.dumps({"disk": 0, "op": sys.argv[1], "name": sys.argv[2]}).encode()
    body = b"x" if sys.argv[1] == "Put" else b""
    s.sendall(struct.pack("<Q", len(head)) + head + struct.pack("<Q", len(body)) + body)
    f = s.makefile("rb")
    error = json.loads(f.read(struct.unpack("<Q", f.read(8))[0]))["error"]
    print(f"{sys.argv[3]}:", "reached" if error is None else "refused" if error[0] == "permission" else error)
  '';
  name = "o/${lib.strings.replicate 32 "ab"}/pieces/ab/x";
  probe = pkgs.writeShellScript "git-reach-probe" ''
    export PATH=${lib.makeBinPath [ pkgs.coreutils pkgs.util-linux pkgs.bash pkgs.socat ]}
    says() { if "''${@:2}" >/dev/null 2>&1; then echo "$1: reached"; else echo "$1: refused"; fi; }
    pid=$(cat /run/storage-pid)
    says storage-user test "$(id -un)" = commonty-storage
    says key head -c 32 ${key}
    says key-by-proc head -c 32 "/proc/$pid/root${key}"
    says environ head -c 1 "/proc/$pid/environ"
    says state ls /var/lib/commonty-storage-state
    says signal kill -0 "$pid"
    says feed sh -c 'echo x | socat -u - UNIX-SENDTO:/run/commonty-feed/sock'
    says attach socat -u /dev/null UNIX-CONNECT:/run/commonty-network/attach.sock
    says secret cat /run/secrets/test
    says store socat -u /dev/null UNIX-CONNECT:/run/commonty-retention/store.sock
    ${ask} List o/ store-read
    ${ask} Put ${name} store-write
    ${ask} Delete ${name} store-delete
  '';
  # the site's name, for this VM alone: the links to large files start with it
  cert = pkgs.runCommand "git-reach-cert" { nativeBuildInputs = [ pkgs.openssl ]; } ''
    mkdir $out
    openssl req -x509 -newkey ed25519 -nodes -days 36500 -subj /CN=git.commonty.org \
      -addext subjectAltName=DNS:git.commonty.org -keyout $out/key.pem -out $out/cert.pem
  '';
in
{
  name = "git-reach";
  nodes.box =
    { config, ... }:
    let
      asGit = config.systemd.services.commonty-git.serviceConfig;
      program = settings: {
        serviceConfig = settings // {
          ExecStart = lib.mkForce probe;
          Type = "oneshot";
          Restart = lib.mkForce "no";
        };
      };
    in
    {
      imports = [
        ../../os/services/storage
        ../../os/services/git
        inputs.sops-nix.nixosModules.sops
      ];
      virtualisation.memorySize = 3072;
      commonty.storage = {
        enable = true;
        package = packages.storage;
        region = "r";
        home = "h";
        name = "box";
        worker = null;
        # members by a users log that never answers: it starts, and serves nobody
        usersUrl = "http://127.0.0.1:9";
        usersOwner = lib.strings.replicate 32 "05";
        usersNamesKey = "01" + lib.strings.replicate 31 "00";
        adminKeys = [ "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBl/ayPhbIUyxqvIOPrNXqeJvgx2spIDNAOb+os9No1h" ];
        keyFile = key;
        stateDir = "/var/lib/commonty-storage-state";
        # its capability changes what the checks see
        publicRelay.enable = false;
      };
      commonty.git = {
        enable = true;
        package = packages.git-box;
        site = null;
        tunnel = false;
        namesFile = "/var/lib/git-names";
        every = 2;
        stateDir = "/var/lib/git-served";
        movedFrom = "/var/lib/git-before";
      };
      # as sops leaves a secret of the storage user's
      systemd.tmpfiles.rules = [
        "d /run/secrets 0751 root root -"
        "f /var/lib/git-names 0644 root root -"
        "f /run/secrets/test 0400 commonty-storage commonty-storage - x"
        # what the service kept while it ran as the storage server's user
        "d /var/lib/git-before 0700 commonty-storage commonty-storage -"
        "f /var/lib/git-before/kept-before 0600 commonty-storage commonty-storage - kept"
      ];
      # in the place of the site's way in (the tunnel), on the box itself
      networking.hosts."127.0.0.1" = [ "git.commonty.org" ];
      security.pki.certificateFiles = [ "${cert}/cert.pem" ];
      services.nginx = {
        enable = true;
        virtualHosts."git.commonty.org" = {
          onlySSL = true;
          sslCertificate = "${cert}/cert.pem";
          sslCertificateKey = "${cert}/key.pem";
          locations."/".proxyPass = "http://127.0.0.1:7490";
        };
      };
      systemd.services.git-reach = program asGit;
      systemd.services.git-open = program (
        removeAttrs asGit [ "InaccessiblePaths" "PrivateUsers" ] // { User = "commonty-storage"; Group = "commonty-storage"; }
      );
      # the owner's device, on the box itself: its box is this one's store
      environment.systemPackages = [ pkgs.curl pkgs.git pkgs.git-lfs packages.git-testing packages.storage ];
    };
}
