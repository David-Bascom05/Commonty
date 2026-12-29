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
  # arguments. One thread, so that the service's limits are its whole process's
  session = pkgs.writeShellScript "session" ''
    part=$1; shift
    [ "$part" != network-service ] || part=service
    COMMONTY_TRY_SESSION=$(printf '%s\n' "$@") APPDIR=${programs} APPIMAGE=$0 RUST_TEST_THREADS=1 \
      exec ${programs}/tests/session "the_$part" --exact --nocapture
  '';
in
{
  nodes.machine =
    { ... }:
    {
      virtualisation.tpm.enable = true;
      virtualisation.memorySize = 1536;
      security.tpm2.enable = true;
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
      # her box, on this same computer: nobody's session
      systemd.services.attic = {
        wantedBy = [ "multi-user.target" ];
        serviceConfig.ExecStart = "${session} box /srv/box";
      };
    };
}
