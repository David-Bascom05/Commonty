# The egress rules of a box's guests, hosted computers and CI jobs alike
# (core/compute/core/src/egress.rs has the lists): a table of its own on the
# users their connections are made by, loaded before any of them starts, and
# the home's networks in it kept as the box's routes are.
{ lib, pkgs }:
{
  # commonty-<name>: the table, and the two services' names before
  # -firewall and -lan
  name,
  # the users, FIRST-LAST
  uids,
  # what the rules are for, in the services' descriptions
  what,
  # a file made once they hold, for who must not begin before
  loaded ? null,
  # services that require the rules: started once they hold
  waiting ? [ ],
  # the program that writes them
  box ? lib.getExe (pkgs.callPackage ../../core/compute/package.nix { }),
}:
{
  "commonty-${name}-firewall" = {
    description = "${what}: egress rules";
    wantedBy = [ "multi-user.target" ];
    after = [ "nftables.service" "network-online.target" ];
    wants = [ "network-online.target" ];
    path = [ pkgs.iproute2 pkgs.nftables pkgs.coreutils ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      # nobody's guests run without the rules, so a failure at boot must not
      # last until the next one
      Restart = "on-failure";
      RestartSec = 5;
    };
    # one transaction: started again, the old rules hold until the new do
    script = ''
      rules=$(${box} firewall --table commonty-${name} --uids ${uids})
      lan=$(${box} lan --table commonty-${name})
      printf '%s\n' 'table inet commonty-${name} {}' 'delete table inet commonty-${name}' "$rules" "$lan" | nft -f -
      ${lib.optionalString (loaded != null) "touch ${loaded}"}
      # a failed try took these down with it, and systemd doesn't start them
      # again by itself
      systemctl start --no-block ${lib.escapeShellArgs ([ "commonty-${name}-lan.service" ] ++ waiting)}
    '';
  };
  # the home's networks follow the box's routes: a new DHCP lease or IPv6
  # prefix is in the set within seconds
  "commonty-${name}-lan" = {
    description = "${what}: the home's networks, kept in the egress rules";
    wantedBy = [ "multi-user.target" ];
    after = [ "commonty-${name}-firewall.service" ];
    requires = [ "commonty-${name}-firewall.service" ];
    path = [ pkgs.iproute2 pkgs.nftables pkgs.coreutils ];
    serviceConfig = {
      Restart = "always";
      RestartSec = 5;
    };
    script = ''
      ${box} lan --table commonty-${name} | nft -f -
      ip monitor route | while read -r _; do
        ${box} lan --table commonty-${name} | nft -f -
      done
    '';
  };
}
