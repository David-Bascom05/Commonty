# The private network while Commonty is locked, in a person's real systemd
# session with a TPM (docs/design/network-locked.md): app/network's own test
# program is the app, without its window, and is started again by the app's own
# code as the service. ann may use the TPM, ben may not.
{ inputs, self }:
{ pkgs, lib, ... }:
let
  rust = import ../../core/rust.nix { inherit pkgs lib; };
  # Nix gives a crate its own folder alone: the records its tests share with
  # core/network's are put beside them
  programs =
    (rust.workspace { }).workspaceMembers.commonty-app-network.testPrograms.overrideAttrs
      (old: {
        postPatch = (old.postPatch or "") + ''
          cp -r ${../../core/network/tests/world} tests/world
          sed -i 's|"../../../core/network/tests/world/mod.rs"|"world/mod.rs"|' tests/*.rs
        '';
      });
  # each of its parts by the name the machine's script looks for. The app starts
  # what APPIMAGE names, when it lies in APPDIR itself: this, with the service's
  # arguments.
  session = pkgs.writeShellScript "session" ''
    part=$1; shift || true
    [ "$part" != network-service ] || part=service
    [ "$part" != network-notice ] || part=notice
    [ "$part" != network-signin ] || part=signin
    [ "$part" != network-signin-window ] || part=window
    # a press of the notice opens the app
    [ -n "$part" ] || exec touch "$HOME/opened"
    [ "$part" != network-helper ] || part=helper PATH=/tmp/first:/run/current-system/sw/bin
    # the app reads its port there, and the test's own frame says more
    [ "$part" != signin ] || exec > >(exec ${pkgs.gnugrep}/bin/grep --line-buffered -o '[0-9]\{4,5\}$')
    COMMONTY_TRY_SESSION=$(printf '%s\n' "$@") APPDIR=${programs} APPIMAGE=$0 \
      exec ${programs}/tests/session "the_$part" --exact --nocapture
  '';
in
{
  passthru.scriptEnv.cafe = "${pkgs.python3}/bin/python3 ${./way-out-cafe.py}";
  nodes.machine =
    { ... }:
    {
      virtualisation.tpm.enable = true;
      virtualisation.memorySize = 1536;
      security.tpm2.enable = true;
      # an administrator who says yes to what ann's app asks for
      security.polkit.enable = true;
      security.polkit.extraConfig = ''
        polkit.addRule(function(action, subject) {
          if (action.id == "org.freedesktop.policykit.exec" && subject.user == "ann") return polkit.Result.YES;
        });
      '';
      users.users.ann = {
        isNormalUser = true;
        password = "ann";
        extraGroups = [ "tss" ];
      };
      users.users.ben = {
        isNormalUser = true;
        password = "ben";
      };
      environment.systemPackages = [
        pkgs.nftables
        pkgs.iproute2
        pkgs.curl
        # ann's desktop, as far as its notices go
        (pkgs.writeShellScriptBin "a-desktop" ''
          exec ${pkgs.python3.withPackages (p: [ p.dbus-next ])}/bin/python3 -u ${./a-desktop.py}
        '')
        # opening Commonty, as a person does from their session
        (pkgs.writeShellScriptBin "commonty-here" ''
          mkdir -p ~/app
          [ -p ~/app/ask ] || mkfifo ~/app/ask
          exec ${session} app /srv/box ~/app >> ~/log 2>&1
        '')
      ];
      systemd.tmpfiles.rules = [
        "d /srv/box 0755 root root"
        "d /srv/box/offered 1777 root root"
      ];
      # what her box finds wherever it is asked for
      systemd.services.site = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.ExecStart = "${pkgs.python3}/bin/python3 -m http.server --bind 127.0.0.1 --directory ${pkgs.writeTextDir "index.html" "a site"} 8080";
      };
      # her box, on this same computer: nobody's session
      systemd.services.attic = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.ExecStart = "${session} box /srv/box";
      };
    };
}
