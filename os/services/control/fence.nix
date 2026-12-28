# What a tunnel program (cloudflared) may reach. Where it hands its visitors on
# to is Cloudflare's word, not this box's, so it is held to `ports` of this box,
# to the names it asks for and to Cloudflare's tunnel servers. Everything else
# its account sends is refused: the box's other services, the home's devices,
# other boxes, the internet, IPv6 whole. tests/lib/egress.sh tries these rules
{ lib, pkgs }:
{
  rules =
    { uid, ports }:
    {
      family = "inet";
      content = ''
        chain output {
          type filter hook output priority filter; policy accept;
          meta skuid != ${toString uid} accept
          ct direction reply ct state established accept
          ip daddr 127.0.0.1 tcp dport { ${lib.concatMapStringsSep ", " toString ports} } accept
          ip daddr { 1.0.0.1, 1.1.1.1 } meta l4proto { tcp, udp } th dport 53 accept
          ip daddr 198.41.128.0/17 meta l4proto { tcp, udp } th dport 7844 accept
          reject
        }
      '';
    };
  # it looks names up itself, and at Cloudflare: the home's router is a device
  # of the home. No Unix socket either, which the rules above do not see
  service = {
    BindReadOnlyPaths = [ "${pkgs.writeText "resolv.conf" "nameserver 1.1.1.1\nnameserver 1.0.0.1\n"}:/etc/resolv.conf" ];
    RestrictAddressFamilies = [
      "AF_INET"
      "AF_INET6"
      "AF_NETLINK"
    ];
    PrivateDevices = true;
    RestrictNamespaces = true;
    SystemCallArchitectures = "native";
  };
}
