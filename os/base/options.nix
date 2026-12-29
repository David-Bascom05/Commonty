# What a box is given: the fleet's settings (fleet/fleet.json), and what its install
# found out about the machine (fleet/boxes/<name>.json)
{ config, lib, ... }:
{
  options.commonty.initrdModules = lib.mkOption {
    type = lib.types.listOf lib.types.str;
    default = [ ];
    description = "Drivers this box needs before its disks are open: storage and the wired network.";
  };
  config.boot.initrd.availableKernelModules = config.commonty.initrdModules;

  options.commonty.fleet = {
    compute = lib.mkOption {
      type = lib.types.attrsOf lib.types.anything;
      default = { };
      description = "The fleet's rules for remote computers and sites (docs/design/compute.md): read by the controller; a box only carries them.";
    };
    releaseSources = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Where releases are published. One ending in /releases (GitHub's) is read through the signed index in its release tagged index.";
    };
    releaseCaches = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "Binary caches the released systems come from.";
    };
    releaseKeys = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "SSH public keys a release may be signed with: the admin's and the offline spare.";
    };
    releaseLog = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = "Take only releases the release log has, and only a log that grows from the one seen last (docs/internal/releases.md, The release log).";
    };
    releaseProvenance = lib.mkOption {
      type = lib.types.nullOr (lib.types.attrsOf lib.types.anything);
      default = null;
      description = "Who may build a release CI's key signs (keys), and the Sigstore keys that vouch for it: GitHub's build provenance, checked before a CI release is taken (docs/design/repository-ci.md, Build provenance). null: a release signed with no person's key is refused.";
    };
    unlockUrl = lib.mkOption {
      type = lib.types.str;
      description = "Where the service keeping each box's second half of its disk key answers.";
    };
    sshDomain = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Where boxes are reached from outside: ssh-<box>.<this>, through its tunnel.";
    };
    alertsUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Where boxes report how they are. null: nowhere.";
    };
    crashUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Where the app sends the crash reports a person chose to send (docs/design/app.md, Crash reports). Boxes send none.";
    };
    secretsEditors = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      description = "The admin's age recipients, which can open every box's secrets file.";
    };
    recoveryRecipient = lib.mkOption {
      type = lib.types.str;
      description = "The recovery key's public half (age1...): every box's disk key is kept encrypted to it.";
    };
    storageUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The storage service: relay, repair leases, spot checks.";
    };
    transportRelays = lib.mkOption {
      type = lib.types.listOf (lib.types.strMatching "https://[a-z0-9.-]+");
      default = [ ];
      description = "Relays on our own boxes for the transport between boxes and devices (docs/design/transport.md); never n0's.";
    };
    storageWorkerKey = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = null;
      description = "The storage service's public key, which signs repair receipts and spot checks.";
    };
    mailUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The mail service: the hold boxes take members' sealed mail from.";
    };
    mailWorkerKey = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = null;
      description = "The mail service's public key: devices believe sender checks only under it.";
    };
    mailPushVapid = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The mail service's web push (VAPID) public key. The app reads it; boxes do not.";
    };
    fcm = lib.mkOption {
      type = lib.types.nullOr (lib.types.attrsOf lib.types.str);
      default = null;
      description = "The Firebase project the Android app takes its push wake-ups from (projectId, appId, apiKey, senderId; none secret). The app reads it; boxes do not.";
    };
    usersUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The users service: its names log says whose a username is.";
    };
    gitUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The git site, which boxes serve public repositories at (docs/design/git.md). null: no box serves git.";
    };
    sites = lib.mkOption {
      type = lib.types.nullOr (
        lib.types.submodule {
          options = {
            domain = lib.mkOption {
              type = lib.types.strMatching "[a-z0-9-]+(\\.[a-z0-9-]+)+";
              description = "The domain sites stand under.";
            };
            zone = lib.mkOption {
              type = lib.types.str;
              description = "That domain's zone at Cloudflare, for the controller.";
            };
            ownerOnly = lib.mkOption {
              type = lib.types.bool;
              default = false;
              description = "Only the fleet's owner has sites, on boxes of the owner's; the domain may then be Commonty's own.";
            };
            doors = lib.mkOption {
              type = lib.types.listOf (lib.types.strMatching "[0-9a-f]{64}");
              default = [ ];
              description = "With ownerOnly, the owner's boxes besides the pinned ones that visitors may come in by, by key.";
            };
            servers = lib.mkOption {
              type = lib.types.bool;
              default = false;
              description = "A site may have a server (docs/design/sites.md): the app sets one up only then.";
            };
            boxes = lib.mkOption {
              type = lib.types.listOf (lib.types.strMatching "[0-9a-f]{64}");
              default = [ ];
              description = "With ownerOnly, the owner's boxes that hold sites, by storage key: the app puts sites on no other, and no front door sends a visitor to any other.";
            };
            own = lib.mkOption {
              type = lib.types.nullOr (lib.types.attrsOf lib.types.int);
              default = null;
              description = "How many domains of their own members may bring (core/control/worker/src/domains.rs, Limits). null: none.";
            };
          };
        }
      );
      default = null;
      description = "Members' sites (docs/design/sites.md, Switching it on): what the app, the boxes and the controller all go by. null: there are none.";
    };
    usersOwner = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = null;
      description = "The fleet's key, which owns the users service: the app's, and the boxes', which check the names log with it for members an admin removed.";
    };
    usersNamesKey = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = null;
      description = "The users service's names key (its NAMES_SEED's public half): the storage service checks the table of removed members with it.";
    };
    controlUrl = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "The control Worker (docs/design/control-plane.md), which places services on boxes. null: boxes run what they run without it.";
    };
    controlKey = lib.mkOption {
      type = lib.types.nullOr (lib.types.strMatching "[0-9a-f]{64}");
      default = null;
      description = "The control Worker's public key: boxes take only plans it signed.";
    };
    controlEpoch = lib.mkOption {
      type = lib.types.ints.positive;
      default = 1;
      description = "The control Worker's key epoch, raised only by an authenticated recovery.";
    };
    adminKeys = lib.mkOption {
      type = lib.types.nonEmptyListOf lib.types.str;
      description = "SSH public keys that log in as admin: the laptop's TPM key and the offline spare.";
    };
  };
}
