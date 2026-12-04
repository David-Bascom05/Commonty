# The installer proves to the admin's machine that it booted from a stick that
# machine wrote, so no one has to read its fingerprint off a screen. The stick
# carries a ticket; the installer makes its own SSH key, as ever, and answers
# with a keyed hash of its public half. Nothing private is made anywhere else
{
  config,
  lib,
  pkgs,
  ...
}:
{
  options.commonty.ticketFile = lib.mkOption {
    type = lib.types.str;
    default = "/iso/commonty-ticket";
    description = "The ticket the stick was written with.";
  };

  config = {
    environment.systemPackages = [ pkgs.efibootmgr ];

    systemd.services.commonty-proof = {
      description = "Answer for this installer with the stick's ticket";
      wantedBy = [ "multi-user.target" ];
      after = [ "sshd.service" ];
      path = [
        pkgs.openssl
        pkgs.gawk
      ];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
      };
      script = ''
        ticket=${config.commonty.ticketFile}
        [ -r "$ticket" ] || exit 0
        for _ in $(seq 1 60); do
          [ -s /etc/ssh/ssh_host_ed25519_key.pub ] && break
          sleep 1
        done
        key=$(awk '{print $1" "$2}' /etc/ssh/ssh_host_ed25519_key.pub)
        printf 'commonty installer v1\n%s' "$key" |
          openssl dgst -sha256 -mac HMAC -macopt "hexkey:$(cat "$ticket")" -r |
          awk '{print $1}' >/run/commonty-installer.proof
      '';
    };
  };
}
