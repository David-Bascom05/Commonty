{
  inputs,
  self,
  pkgs,
}:
let
  android = pkgs.callPackage ../app/android.nix { };
  # a test is <area>/<name>.nix (the machines) and <area>/<name>.py (what
  # happens to them)
  # values the Nix side computed reach the script as one name, `nix`; tests
  # that install a box start with the shared helpers
  # home-loss protection is off in what ships (core/storage/store/src/
  # protection.rs): the tests of the protection itself run machines built with
  # it, and prove nothing of a release until it is turned on
  protected = [
    "storage/retention"
    "storage/protected"
    "storage/expiry"
  ];
  withProtection = p: p.extend (_: _: { commontyHomeLossProtection = true; });
  # the flake's packages a test's machines take, as flake.nix makes them, from
  # the package set given (the vm-builds check holds them to flake.nix's)
  packagesFrom = p: {
    storage = p.callPackage ../core/storage/package.nix { };
    accounts = p.callPackage ../core/accounts/package.nix { };
    commonty = p.callPackage ../core/cli/package.nix { };
    git-box = p.callPackage ../core/git/package.nix { forBox = true; };
    git-testing = p.callPackage ../core/git/package.nix { testing = true; };
    control-agent = p.callPackage ../core/control/package.nix { };
  };
  system = pkgs.stdenv.hostPlatform.system;
  vm =
    area: name:
    {
      helpers ? [ ],
      # seconds: no test is worth waiting longer for
      timeout ? 600,
      # more values for the script's `nix`
      env ? { },
      # the test script, when another test's
      script ? name,
    }:
    let
      protects = builtins.elem "${area}/${name}" protected;
      machines = if protects then withProtection pkgs else pkgs;
    in
    machines.testers.runNixOSTest (
      { config, ... }:
      {
        inherit name;
        globalTimeout = timeout;
        node.specialArgs = { inherit inputs; };
        imports = [
          (import ./${area}/${name}.nix {
            inherit inputs;
            self =
              if protects then
                self // { packages = self.packages // { ${system} = packagesFrom machines; }; }
              else
                self;
          })
        ];
        defaults.imports = [ ../os/base/system/kernel.nix ];
        # a test's VMs have no hardware for firmware or microcode, and no one
        # reads their manuals
        defaults.hardware.enableRedistributableFirmware = pkgs.lib.mkForce false;
        defaults.hardware.cpu.amd.updateMicrocode = pkgs.lib.mkForce false;
        defaults.hardware.cpu.intel.updateMicrocode = pkgs.lib.mkForce false;
        defaults.documentation.enable = pkgs.lib.mkDefault false;
        testScript =
          "nix = ${
            builtins.toJSON (
              # whether these machines have home-loss protection: "yes" or ""
              { protects = if protects then "yes" else ""; } // (config.passthru.scriptEnv or { }) // env
            )
          }\n"
          + pkgs.lib.concatMapStrings builtins.readFile helpers
          + builtins.readFile ./${area}/${script}.py;
        # a VM's QEMU network reaches nothing outside (a container, a box as
        # tests/lib/box-container.nix makes it, has no QEMU network)
        nodeDefaults.virtualisation.restrictNetwork = true;
      }
    );
  # the system fonts the checks have: letters, and emoji, for Chromium ends on
  # a sign that no font has
  fonts = pkgs.makeFontsConf {
    fontDirectories = [
      pkgs.dejavu_fonts.minimal
      pkgs.noto-fonts-color-emoji
    ];
  };
  # a check in a real Chromium, "$chromium" in its script. It has a font, and
  # is told plainly when Chromium finds none. Every such check is made with it
  # (.github/tests/test_browser_checks.py)
  inBrowser =
    name: tools: script:
    pkgs.runCommand name
      {
        nativeBuildInputs = [ pkgs.nodejs ] ++ tools;
        FONTCONFIG_FILE = fonts;
      }
      ''
        export HOME=$TMPDIR chromium=${pkgs.chromium}/bin/chromium
        mkdir font
        cp ${./window/corner.mjs} font/corner.mjs
        cp ${./window/font.mjs} font/font.mjs
        node font/font.mjs "$chromium"
        ${script}
      '';
  # a box of each architecture must at least evaluate, whichever machine
  # checks; one is only supported once it has run (docs/design/os.md)
  evaluates =
    system:
    (self.lib.mkBox {
      name = "box";
      fleet = {
        adminKeys = [ "ssh-ed25519 AAAA test" ];
        unlockUrl = "https://unlock.invalid";
        recoveryRecipient = "age1test";
        releaseSources = [ "https://releases.invalid" ];
        releaseCaches = [ "https://cache.invalid" ];
        releaseKeys = [ "ssh-ed25519 AAAA test" ];
      };
      facts = {
        inherit system;
        hostId = "8425e349";
        disks = {
          system = [ "/dev/disk/by-id/a" ];
          data = [ ];
        };
        initrdModules = [ ];
      };
    }).config.system.build.toplevel.drvPath;
  # the box's settings, for a fleet with or without the storage service, and a
  # secrets file with or without the owner's key
  storageOf =
    fleet: facts: secrets:
    (self.lib.mkBox {
      name = "box";
      inherit secrets;
      fleet = {
        adminKeys = [ "ssh-ed25519 AAAA test" ];
        unlockUrl = "https://unlock.invalid";
        recoveryRecipient = "age1test";
      }
      // fleet;
      facts = {
        system = "x86_64-linux";
        # a box with the memory to store (os/services/storage/capability.nix)
        memory = 8 * 1024 * 1024 * 1024;
        hostId = "8425e349";
        disks = {
          system = [ "/dev/disk/by-id/a" ];
          data = [ ];
        };
        initrdModules = [ ];
      }
      // facts;
    }).config;
  # installing and enrolling a box takes minutes: done once, and kept
  enrolledArgs = {
    helpers = [
      ./lib/installed.py
      ./lib/restore.py
    ];
    timeout = 900;
  };
  enrolled = vm "install" "enrolled" enrolledArgs;
  fromEnrolled =
    area: name: more:
    fromEnrolledFor 1200 area name more;
  fromEnrolledFor =
    timeout: area: name: more:
    vm area name {
      # several restarts each
      inherit timeout;
      helpers = [
        ./lib/installed.py
        ./lib/restore.py
      ]
      ++ more;
      env.fixture = "${enrolled}";
    };
  # What the public repository may not hold in a box's files or fleet.json
  # (docs/design/accounts.md, Privacy): each names a person or a place. Public
  # keys are base64, bech32 or hex, so none of these can match one.
  denied = {
    # a disk's serial number, and the world-unique ids of disks
    "a disk by serial" = "/dev/disk/by-id/|wwn-0x[0-9a-fA-F]+|nvme-eui\\.";
    # an email address, or a key comment naming a user on a host
    "an address or user@host" = "[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+";
    "a network card's MAC" = "[0-9A-Fa-f]{2}(:[0-9A-Fa-f]{2}){5}";
    # where a box is on the internet, or in a house
    "an IP address" = "(^|[^0-9.])[0-9]{1,3}(\\.[0-9]{1,3}){3}($|[^0-9.])";
    # whose files the boxes keep: it lives in their secrets
    "the storage owner" = "\"storageOwner\"";
  };
  offences =
    text:
    builtins.filter (what: builtins.length (builtins.split denied.${what} text) > 1) (
      builtins.attrNames denied
    );
  publicFiles = [
    "fleet/fleet.json"
  ]
  ++ pkgs.lib.optional (builtins.pathExists ../fleet/accounts.json) "fleet/accounts.json"
  ++ map (f: "fleet/boxes/${f}") (builtins.attrNames (builtins.readDir ../fleet/boxes));

  # every *.test.mjs in app/web, found and run where it lies beside the scripts
  # it tests: a new one needs no line here, nor in test_checks_run.py
  pageTests = pkgs.runCommand "page-tests" { nativeBuildInputs = [ pkgs.nodejs ]; } ''
    cp -r ${../app/web} web
    find web -name '*.test.mjs' | sort > files
    [ -s files ]
    HOME=$TMPDIR xargs -x -n 10000 node --test < files
    mv files $out
  '';
in
{
  # nothing in the public files ties a box to a person or a place; the deny
  # list itself is shown to catch each kind, and to pass public keys
  public-facts =
    let
      caught = {
        "/dev/disk/by-id/ata-TOSHIBA_THNSNK256GVN8_Y6RS10QFTNLV" = "a disk by serial";
        "/dev/disk/by-id/wwn-0x500080d91090938d" = "a disk by serial";
        "nvme-eui.0025385b71b0d1b2" = "a disk by serial";
        "someone@example.org" = "an address or user@host";
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIE/j6i6hd+rHker0PUDNdOD44UUFDMDgHK2tSj1cUJVb david@laptop" =
          "an address or user@host";
        "52:54:00:12:34:56" = "a network card's MAC";
        "\"addr\": \"192.168.1.21\"" = "an IP address";
        "203.0.113.7" = "an IP address";
        "{ \"storageOwner\": \"aa\" }" = "the storage owner";
      };
      passed = [
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIE/j6i6hd+rHker0PUDNdOD44UUFDMDgHK2tSj1cUJVb commonty offline spare"
        "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBIlydljnjANITBZk+xO+qdFXB2Mz4Ky+EBr4emLMaeyuc7IKlaQ0YPePwdgtWGtdby22ZyrkhoEhmrqPQGrLFsc= commonty admin (laptop TPM)"
        "age1tag1qvukmg8yjfl9anffekuj9aa6q8790zrsuellwyl524vmq8cwma2sx9x2kyj"
        "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEHjRts0FB4+CbMeibQS8EuHBrYouqnNnK7NMq41mEDLw8MO2QGq/7hKx6kzkyDPfiAzswNxtfWhfpX+ZYij+LWg=="
        "/dev/disk/by-partuuid/2b78d28e-f567-4f12-91f3-fef280928460"
        "2222222222222222222222222222222222222222222222222222222222222222"
        "SHA256:v5yb2cCo5TTI/FDq91oalH4HyZUu0SoivCp9oKobfj0"
        "https://github.com/David-Bascom05/Commonty/releases/latest/download"
        "https://github.com/David-Bascom05/Commonty/releases"
        "\"timeZone\": \"America/New_York\""
        "\"storageUrl\": \"https://storage.example.workers.dev\""
      ];
      wrongly = builtins.filter (t: offences t != [ caught.${t} ]) (builtins.attrNames caught);
      blamed = builtins.filter (t: offences t != [ ]) passed;
      found = builtins.concatMap (
        f: map (what: "${f}: ${what}") (offences (builtins.readFile (../. + "/${f}")))
      ) publicFiles;
    in
    assert builtins.elem "fleet/boxes/home1.json" publicFiles;
    if wrongly != [ ] || blamed != [ ] then
      throw "public-facts: the deny list misses ${toString wrongly} or blames ${toString blamed}"
    else if found != [ ] then
      throw "public files name a person or a place: ${builtins.concatStringsSep "; " found}"
    else
      pkgs.writeText "public-facts" (builtins.concatStringsSep "\n" publicFiles);

  # what the VM tests build (docs/design/repository-ci.md, VM tests' builds):
  # the protection tests' machines get the flake's own packages but for the
  # feature, and the full image's stored disk never reaches a box
  vm-builds =
    let
      same = packagesFrom pkgs;
      moved = builtins.filter (n: same.${n}.drvPath != self.packages.${system}.${n}.drvPath) (
        builtins.attrNames same
      );
      full =
        let
          with' = storedPin: pkgs.callPackage ../core/ci/images/ubuntu-full { inherit storedPin; };
          none = with' null;
          pin = recipe: {
            inherit recipe;
            sha256 = pkgs.lib.fixedWidthString 64 "0" "";
            parts = [
              {
                url = "https://example.invalid/github.qcow2.part-000";
                hash = pkgs.lib.fakeHash;
              }
            ];
          };
        in
        {
          inherit none;
          fake = with' (pin none.recipe);
          stale = with' (pin "/nix/store/another.drv");
        };
    in
    assert moved == [ ] || throw "tests/default.nix's packagesFrom differs from flake.nix: ${toString moved}";
    # the full image's stored disk (core/ci/images/ubuntu-full): a box's image
    # never reads it, and the test takes it only for the very recipe it was
    # made from
    assert full.fake.image.drvPath == full.none.image.drvPath;
    assert full.none.testImage.drvPath == full.none.image.drvPath;
    assert full.stale.testImage.drvPath == full.none.image.drvPath;
    assert full.fake.testImage.drvPath != full.none.image.drvPath;
    pkgs.writeText "vm-builds" (builtins.concatStringsSep "\n" (builtins.attrNames same));

  # every admin key is a release key: readers of the users log check a
  # declared account (fleet/accounts.json) against adminKeys, and only a
  # release key may declare one (docs/design/accounts.md, Declared accounts)
  fleet-keys =
    let
      fleet = builtins.fromJSON (builtins.readFile ../fleet/fleet.json);
      id = k: builtins.concatStringsSep " " (pkgs.lib.take 2 (pkgs.lib.splitString " " k));
      releases = map id fleet.releaseKeys;
      stray = builtins.filter (k: !(builtins.elem (id k) releases)) fleet.adminKeys;
    in
    if stray != [ ] then
      throw "fleet.json: admin keys that are no release key: ${toString stray}"
    else
      pkgs.writeText "fleet-keys" (builtins.concatStringsSep "\n" releases);

  # a box says when it runs on its battery (os/base/alerts)
  power-report = pkgs.runCommand "power-report" { nativeBuildInputs = [ pkgs.jq ]; } ''
    bash ${./alerts/power.sh} ${../os/base/alerts/report.sh}
    touch $out
  '';

  # what the box report says of the boxes storing with it: "ONE COPY ONLY"
  # only for a list that was read (commonty-storage-box peers checks each
  # entry), and a list that cannot be fetched as its own matter
  storage-alone = pkgs.runCommand "storage-alone" { nativeBuildInputs = [ pkgs.jq pkgs.gawk ]; } ''
    bash ${./alerts/boxes-list.sh} ${../os/base/alerts/report.sh}
    touch $out
  '';

  # what a box needs before its disks open: a machine whose early boot lacked
  # a GPU's driver and firmware did not boot (docs/design/os.md, Unlock). The
  # VM tests turn firmware off, having no hardware, so none of them can see it
  early-boot =
    let
      box = storageOf { } { initrdModules = [ "amdgpu" ]; } null;
    in
    assert builtins.elem "amdgpu" box.boot.initrd.kernelModules;
    assert box.hardware.enableRedistributableFirmware;
    assert box.hardware.cpu.amd.updateMicrocode;
    # evaluated whole: a box's own assertions too, such as its kernel's (kernel.nix)
    assert box.system.build.toplevel.drvPath != "";
    pkgs.runCommand "early-boot" { } "touch $out";

  # every relative link in the docs and READMEs resolves
  docs-links = pkgs.runCommand "docs-links" { nativeBuildInputs = [ pkgs.python3 ]; } ''
    python3 ${./docs-links.py} ${self} > $out || { cat $out; exit 1; }
  '';

  # no Worker reads the caller's address but where listed, and every Worker
  # deploys with its logs off (docs/design/addresses.md)
  no-addresses = pkgs.runCommand "no-addresses" { nativeBuildInputs = [ pkgs.gnugrep pkgs.gawk pkgs.findutils ]; } ''
    bash ${./no-addresses.sh} ${self} > $out || { cat $out; exit 1; }
  '';

  # the merge queue's logic against a stand-in GitHub (docs/design/ci.md,
  # Merge queue)
  merge-queue =
    pkgs.runCommand "merge-queue"
      {
        nativeBuildInputs = [
          pkgs.python3
          pkgs.git
          pkgs.jq
        ];
      }
      ''
        # queue.py beside gate.py, whose no-machine rule it uses
        bash ${./ci/queue.sh} ${../.github}/queue.py ${./ci/queue-github.py} > log
        cat log
        mv log $out
      '';

  # every icon is what app/logo/generate.py makes from the one logo, and there
  # is no other (app/logo/README.md)
  logo = pkgs.runCommand "logo" { nativeBuildInputs = [ pkgs.python3 pkgs.librsvg pkgs.imagemagick ]; } ''
    python3 -B ${self}/app/logo/test.py -v
    touch $out
  '';

  # no cookie for the whole domain anywhere (docs/design/compute.md)
  cookies = pkgs.runCommand "cookies" { nativeBuildInputs = [ pkgs.python3 ]; } ''
    python3 ${./cookies.py} ${self} > $out || { cat $out; exit 1; }
  '';

  # git.commonty.org's page, for an anonymous visitor in a real browser
  # (tests/git/site-test.sh)
  git-site = inBrowser "git-site" [ pkgs.python3 pkgs.curl ] ''
    bash ${./git/site-test.sh} ${./git} ${pkgs.callPackage ../app/git-site.nix { }} "$chromium" > log
    cat log
    mv log $out
  '';


  # every page of the app's screens reached, and left to its parent, by the
  # links that show (tests/ui/crawl.js), and a repository's settings used with a
  # box that answers late or not at all (tests/ui/settings.js), and its front page
  # over runs run again and a count still going (tests/ui/front.js), and a pull
  # request's files with comments on their lines (tests/ui/pull.js), and each tab
  # of a repository pressed for the first time (tests/ui/tabs.js)
  # A part that is red lets the others run; every red one is named at the end
  ui-crawl = inBrowser "ui-crawl" [ pkgs.python3 pkgs.curl ] ''
    red=""
    for part in crawl settings front pull tabs; do
      rm -rf served home
      bash ${./ui/crawl-test.sh} ${./ui} ${../app/web} "$chromium" $part ${../app/site} >> log || red="$red $part"
    done
    cat log
    [ -z "$red" ] || { echo "ui-crawl: red:$red"; exit 1; }
    mv log $out
  '';

  # Photos' video player in a real Chromium, on phone-like samples made with
  # ffmpeg (tests/photos/video-test.sh)
  photos-video = inBrowser "photos-video" [ pkgs.python3 pkgs.curl ] ''
    bash ${./photos/video-test.sh} ${./photos} ${../app/web} "$chromium" ${pkgs.ffmpeg-headless}/bin/ffmpeg > log
    cat log
    mv log $out
  '';

  # Files' and Mail's long lists in a real Chromium (tests/web/lists-test.sh)
  long-lists = inBrowser "long-lists" [ pkgs.python3 pkgs.curl ] ''
    bash ${./web/lists-test.sh} ${./web} ${../app/web} "$chromium" ${./photos/serve.py} > log || { cat log; exit 1; }
    cat log
    mv log $out
  '';

  # the kit's picker in a real Chromium: its place, its keys, a thousand entries
  # (tests/kit/picker.sh)
  kit-picker = inBrowser "kit-picker" [ pkgs.python3 pkgs.curl ] ''
    bash ${./kit/picker.sh} ${./kit} ${../app/web} "$chromium" ${./photos/serve.py} > log || { cat log; exit 1; }
    mv log $out
  '';

  # every error the app shows can be copied, without what a person wrote
  # (tests/errors/errors.sh)
  app-errors = inBrowser "app-errors" [ pkgs.python3 pkgs.curl ] ''
    bash ${./errors/errors.sh} ${./errors} ${../app/web} "$chromium" > log || { cat log; exit 1; }
    mv log $out
  '';

  # the kit's icons in the app's own engine at whole and fractional scales: no
  # line beside one (tests/kit/icon-lines.sh)
  icon-lines =
    pkgs.runCommand "icon-lines"
      {
        nativeBuildInputs = [
          pkgs.gobject-introspection
          pkgs.sway-unwrapped
          pkgs.grim
          (pkgs.python3.withPackages (p: [
            p.pygobject3
            p.pillow
          ]))
        ];
        buildInputs = [
          pkgs.gtk3
          pkgs.webkitgtk_4_1
        ];
        FONTCONFIG_FILE = fonts;
        # Mesa's EGL in software: there is no /run/opengl-driver in the build
        __EGL_VENDOR_LIBRARY_FILENAMES = "${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json";
        LIBGL_DRIVERS_PATH = "${pkgs.mesa}/lib/dri";
        # GTK's text scale is in these: without them every length is 0
        XDG_DATA_DIRS = pkgs.lib.concatMapStringsSep ":" (p: "${p}/share/gsettings-schemas/${p.name}") [
          pkgs.gsettings-desktop-schemas
          pkgs.gtk3
        ];
      }
      ''
        bash ${./kit/icon-lines.sh} ${./kit} ${../app/web} | tee $out
      '';

  # a page's scroll bar in the app's own engine: moved, it is drawn once and the
  # page is not styled again (tests/kit/bar-end.sh)
  bar-end =
    pkgs.runCommand "bar-end"
      {
        nativeBuildInputs = [
          pkgs.gobject-introspection
          pkgs.sway-unwrapped
          pkgs.grim
          (pkgs.python3.withPackages (p: [
            p.pygobject3
            p.pillow
          ]))
        ];
        buildInputs = [
          pkgs.gtk3
          pkgs.webkitgtk_4_1
        ];
        FONTCONFIG_FILE = fonts;
        # Mesa's EGL in software: there is no /run/opengl-driver in the build
        __EGL_VENDOR_LIBRARY_FILENAMES = "${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json";
        LIBGL_DRIVERS_PATH = "${pkgs.mesa}/lib/dri";
        # GTK's text scale is in these: without them every length is 0
        XDG_DATA_DIRS = pkgs.lib.concatMapStringsSep ":" (p: "${p}/share/gsettings-schemas/${p.name}") [
          pkgs.gsettings-desktop-schemas
          pkgs.gtk3
        ];
      }
      ''
        bash ${./kit/bar-end.sh} ${./kit} ${../app/web} | tee $out
      '';

  # the scripts no build step already lints
  scripts = pkgs.runCommand "scripts" { nativeBuildInputs = [ pkgs.shellcheck ]; } ''
    cat ${../os/base/disks/unlock/lib.sh} ${../os/base/disks/unlock/boot.sh} > unlock-boot.sh
    shellcheck --shell=bash -e SC2154,SC2153 unlock-boot.sh
    shellcheck --shell=sh -e SC2012 ${../core/cli/src/install/probe.sh}
    shellcheck --shell=bash ${./git/site-test.sh} ${./errors/errors.sh} ${./kit/icon-lines.sh} ${./web/lists-test.sh}
    shellcheck --shell=sh ${../proofs/code/record-source.sh}
    shellcheck --shell=bash ${../core/accounts/worker/deploy.sh}
    shellcheck --shell=bash ${./no-addresses.sh}
    shellcheck --shell=bash ${./test-account/live.sh} ${./fixtures/test-library/make.sh}
    cat ${../os/base/disks/unlock/lib.sh} ${../os/base/disks/unlock/enrol.sh} > unlock-enrol.sh
    shellcheck --shell=bash -e SC2154,SC2153 unlock-enrol.sh
    cat ${../os/base/disks/unlock/lib.sh} ${../os/base/disks/unlock/pool-key.sh} > unlock-pool-key.sh
    shellcheck --shell=bash -e SC2154,SC2153 unlock-pool-key.sh
    shellcheck --shell=bash ${../os/base/disks/back.sh}
    ${pkgs.python3}/bin/python3 ${./disks/back.py} ${../os/base/disks/back.sh}
    shellcheck --shell=bash ${../workers/site/deploy.sh}
    shellcheck --shell=bash ${../app/sign-sums.sh}
    shellcheck --shell=bash ${./ci/queue.sh}
    touch $out
  '';
  # a box keeps members' files only once the fleet and its facts say so, and
  # it knows whom to serve: the users log's members, and the owners its secret
  # lists, read from it, never built in
  storage-config =
    let
      service = {
        storageUrl = "https://storage.invalid";
        storageWorkerKey = "2222222222222222222222222222222222222222222222222222222222222222";
      };
      place.storage = {
        region = "us-east";
        home = "house";
      };
      # as sops leaves a file: names plain, values sealed
      sealed = builtins.toFile "box.yaml" "storage-owner: ENC[AES256_GCM,data:x,type:str]\nsops:\n    age: []\n";
      other = builtins.toFile "box.yaml" "tunnel-token: ENC[AES256_GCM,data:x,type:str]\nsops:\n    age: []\n";
      box = storageOf service place sealed;
      on = box.commonty.storage;
      settings = builtins.fromJSON box.environment.etc."commonty-storage/box.json".source.text;
    in
    assert !(storageOf { } place sealed).commonty.storage.enable;
    assert !(storageOf service { } sealed).commonty.storage.enable;
    # a box below the storage memory floor keeps nothing (capability.nix)
    assert !(storageOf service (place // { memory = 1024 * 1024 * 1024; }) sealed).commonty.storage.enable;
    assert !(storageOf service place null).commonty.storage.enable;
    assert !(storageOf service place other).commonty.storage.enable;
    assert on.enable && on.ownersFile == box.sops.secrets.storage-owner.path;
    assert box.sops.secrets.storage-owner.owner == "commonty-storage";
    assert !(settings ? owner) && !(settings ? owner_file) && settings.owners_file == on.ownersFile;
    assert !(box.commonty.fleet ? storageOwner);
    assert on.worker == service.storageUrl && on.relay == service.storageUrl;
    assert on.workerKey == service.storageWorkerKey && on.checkers == [ service.storageWorkerKey ];
    assert on.region == "us-east" && on.home == "house" && on.dataDir == "/data/storage";
    # every storage unit gives up on a thread stuck on a dead disk within
    # seconds, so the box still shuts down (tests/storage/disks.py)
    assert builtins.all (
      u: builtins.elem (box.systemd.services.${u}.serviceConfig.TimeoutStopSec or "") [ "10s" "20s" ]
    ) [ "commonty-storage" "commonty-retention" "commonty-retention-custodian" "commonty-retention-snapshots" ];
    # members an admin removed: read from the users log once the fleet names
    # its key, checked with the admin keys; nothing without it
    assert settings.users == null && settings.users_owner == null;
    assert
      let
        withUsers = storageOf (service // { usersOwner = "3333333333333333333333333333333333333333333333333333333333333333"; }) place sealed;
        u = builtins.fromJSON withUsers.environment.etc."commonty-storage/box.json".source.text;
      in
      u.users == "https://users.commonty.org"
      && u.users_owner == withUsers.commonty.fleet.usersOwner
      && u.admin_keys == [ "ssh-ed25519 AAAA test" ]
      && u.removed_grace == 30 * 24 * 60 * 60
      # reading the log, it serves its members and the secret's owners besides
      && withUsers.commonty.storage.ownersFile == withUsers.sops.secrets.storage-owner.path
      && u.owners_file == withUsers.commonty.storage.ownersFile;
    # with the users service a box stores with no owner's key in its secrets at all
    assert
      let
        members = storageOf (service // { usersOwner = "3333333333333333333333333333333333333333333333333333333333333333"; }) place other;
      in
      members.commonty.storage.enable
      && members.commonty.storage.ownersFile == null
      && !(members.sops.secrets ? storage-owner)
      && (builtins.fromJSON members.environment.etc."commonty-storage/box.json".source.text).owners_file == null;
    pkgs.writeText "storage-config" "ok";

  # a box takes members' mail only once it stores, the fleet has the mail
  # service and its secrets say whose; the list is read from the secret
  # AI on a box is off until its owner turns it on in the app: nothing a
  # release sets starts it (os/services/ai)
  ai-config =
    let
      box = storageOf {
        storageUrl = "https://storage.invalid";
        storageWorkerKey = "2222222222222222222222222222222222222222222222222222222222222222";
        controlUrl = "https://control.invalid";
        controlKey = "3333333333333333333333333333333333333333333333333333333333333333";
        usersOwner = "4444444444444444444444444444444444444444444444444444444444444444";
        usersUrl = "https://users.invalid";
      } {
        storage = {
          region = "us-east";
          home = "house";
        };
        cpus = 24;
        memory = 32 * 1024 * 1024 * 1024;
      } null;
      mark = box.commonty.storage.ai.on;
      units = [ "commonty-ai" "commonty-ai-files" ];
      made = builtins.filter (pkgs.lib.hasInfix mark) box.systemd.tmpfiles.rules;
    in
    assert box.commonty.ai.enable;
    assert builtins.all (
      n:
      let
        s = box.systemd.services.${n};
      in
      s.wantedBy == [ ]
      && s.requiredBy == [ ]
      && s.unitConfig.ConditionPathExists == mark
      && box.systemd.paths.${n}.pathConfig == { PathExists = mark; }
    ) units;
    assert made == [ ];
    pkgs.writeText "ai-config" "ok";
  mail-config =
    let
      service = {
        storageUrl = "https://storage.invalid";
        storageWorkerKey = "2222222222222222222222222222222222222222222222222222222222222222";
        mailUrl = "https://mail.invalid";
      };
      place.storage = {
        region = "us-east";
        home = "house";
      };
      both = builtins.toFile "box.yaml" "storage-owner: ENC[AES256_GCM,data:x,type:str]\nmail-accounts: ENC[AES256_GCM,data:y,type:str]\nsops:\n    age: []\n";
      storesOnly = builtins.toFile "box.yaml" "storage-owner: ENC[AES256_GCM,data:x,type:str]\nsops:\n    age: []\n";
      box = storageOf service place both;
      placed = storageOf (
        service
        // {
          controlUrl = "https://control.invalid";
          controlKey = "3333333333333333333333333333333333333333333333333333333333333333";
          usersOwner = "4444444444444444444444444444444444444444444444444444444444444444";
          usersUrl = "https://users.invalid";
        }
      ) (place // { cpus = 4; memory = 8 * 1024 * 1024 * 1024; }) both;
      settings = builtins.fromJSON box.environment.etc."commonty-mail/box.json".source.text;
    in
    assert box.commonty.mail.enable;
    assert !(storageOf (removeAttrs service [ "mailUrl" ]) place both).commonty.mail.enable;
    assert !(storageOf service place storesOnly).commonty.mail.enable;
    assert !(storageOf service { } both).commonty.mail.enable;
    assert settings.accounts_file == box.sops.secrets.mail-accounts.path;
    # with a users service nothing is written by hand
    assert (storageOf (service // { usersOwner = "4444444444444444444444444444444444444444444444444444444444444444"; usersUrl = "https://users.invalid"; }) place storesOnly).commonty.mail.enable;
    assert box.sops.secrets.mail-accounts.owner == "commonty-storage";
    assert settings.worker == "https://mail.invalid" && settings.data == "/data/storage";
    assert box.systemd.services.commonty-mail.serviceConfig.User == "commonty-storage";
    # with the control agent on, mail runs where the controller places it
    # (two fetchers, on different homes where it can): not at boot
    assert builtins.elem "multi-user.target" box.systemd.services.commonty-mail.wantedBy;
    assert placed.commonty.control.enable;
    assert placed.systemd.services.commonty-mail.wantedBy == [ ];
    assert placed.systemd.services.commonty-storage.wantedBy != [ ];
    assert
      (builtins.head (builtins.filter (c: c.adapter == "SealedMail") placed.commonty.control.contracts)).mode
      == "Replicated";
    pkgs.writeText "mail-config" "ok";

  # a box serves public buckets only once its facts name sites; it then reads
  # nothing of its own store, and the tunnel runs only with its token
  buckets-config =
    let
      service = {
        usersOwner = "4444444444444444444444444444444444444444444444444444444444444444";
        usersNamesKey = "5555555555555555555555555555555555555555555555555555555555555555";
        usersUrl = "https://users.invalid";
      };
      key = "6666666666666666666666666666666666666666666666666666666666666666";
      place.buckets = {
        sites = [ { host = "files.example.invalid"; member = key; account = key; id = key; } ];
        boxes = [ "net:${key}" ];
      };
      none = builtins.toFile "box.yaml" "sops:\n    age: []\n";
      tunnel = builtins.toFile "box.yaml" "buckets-tunnel-token: ENC[AES256_GCM,data:x,type:str]\nsops:\n    age: []\n";
      box = storageOf service place none;
      reached = storageOf service place tunnel;
      unit = box.systemd.services.commonty-buckets.serviceConfig;
      settings = builtins.fromJSON box.environment.etc."commonty-buckets/box.json".source.text;
    in
    assert !(storageOf service { } none).commonty.buckets.enable;
    assert box.commonty.buckets.enable;
    assert settings.listen == "127.0.0.1:7495" && settings.tunnelled;
    assert settings.fleet == service.usersOwner && settings.names_key == service.usersNamesKey;
    assert (builtins.head settings.sites).host == "files.example.invalid" && (builtins.head settings.sites).cap == 0;
    assert unit.DynamicUser && unit.StateDirectory == "commonty-buckets";
    assert !(box.systemd.services ? commonty-buckets-tunnel);
    assert reached.systemd.services ? commonty-buckets-tunnel;
    pkgs.writeText "buckets-config" "ok";

  # the lean Windows image on every box that can run Windows VMs, never by
  # hand (os/services/ci/capability.nix): an x86 box with 16 GiB builds it,
  # boots Windows guests and offers it; one with 8 GiB or an ARM box does not.
  # Building this builds the box's image script (the runtime checks of KVM,
  # VMX or SVM and the licence are in it)
  ci-windows-lean-capability =
    let
      gib = 1024 * 1024 * 1024;
      boxOf =
        memory: system:
        (self.lib.mkBox {
          name = "box";
          fleet = {
            adminKeys = [ "ssh-ed25519 AAAA test" ];
            unlockUrl = "https://unlock.invalid";
            recoveryRecipient = "age1test";
            storageUrl = "https://storage.invalid";
            storageWorkerKey = "2222222222222222222222222222222222222222222222222222222222222222";
            controlUrl = "https://control.invalid";
            controlKey = "3333333333333333333333333333333333333333333333333333333333333333";
            controlEpoch = 1;
            usersOwner = "4444444444444444444444444444444444444444444444444444444444444444";
          };
          facts = {
            inherit system memory;
            hostId = "8425e349";
            disks = {
              system = [ "/dev/disk/by-id/a" ];
              data = [ ];
            };
            initrdModules = [ ];
            cpus = 8;
            storage = {
              region = "us-east";
              home = "house";
            };
            ci = {
              cpus = 4;
              memoryGiB = 8;
              images = [ "nixos" ];
            };
          };
        }).config;
      settings = c: builtins.fromJSON (builtins.unsafeDiscardStringContext c.environment.etc."commonty-ci/config.json".source.text);
      big = boxOf (16 * gib) "x86_64-linux";
      small = boxOf (8 * gib) "x86_64-linux";
      arm = boxOf (16 * gib) "aarch64-linux";
    in
    assert big.commonty.ci.images.build == [ "nixos" "windows-lean" ];
    assert big.commonty.ci.images.memoryGiB == 7;
    assert (settings big).installed ? windows;
    assert builtins.elem "ci-image:windows-lean" big.commonty.control.capabilities;
    assert small.commonty.ci.images.build == [ "nixos" ];
    assert small.commonty.ci.images.memoryGiB == 3;
    assert !((settings small).installed ? windows);
    assert !(builtins.elem "ci-image:windows-lean" small.commonty.control.capabilities);
    assert arm.commonty.ci.images.build == [ "nixos" ];
    # a job's scratch is what it may write, the same on every box; the pool
    # decides at each start
    assert (settings big).installed.maximum_scratch_bytes == 64 * gib;
    assert (settings small).installed.maximum_scratch_bytes == 64 * gib;
    # remote computers on every box that qualifies (os/services/compute/
    # capability.nix): all but 4 GiB of its memory, each core promised twice,
    # its images built
    # by the box itself, and the release says so to the controller
    assert big.commonty.compute.enable;
    assert big.commonty.compute.capacity == { cpuMillis = 16000; memory = 12 * gib; };
    assert builtins.elem "compute-memory:12288" big.commonty.control.capabilities;
    # and the whole machine, hosting computers or not (the allowance)
    assert builtins.elem "box-cpu:8000" big.commonty.control.capabilities;
    assert builtins.elem "box-memory:8192" small.commonty.control.capabilities;
    assert builtins.elem "compute-shared" big.commonty.control.capabilities;
    # boxes of 8, 16 and 33 GB as they report themselves (7, 14 and 30 GiB);
    # on the largest a 12 GiB game server fits beside a 5 GiB computer
    assert
      let
        of = cpus: memoryGiB: (import ../os/services/compute/capability.nix { inherit (pkgs) lib; }).capacity { inherit cpus memoryGiB; };
      in
      of 4 7 == { cpuMillis = 8000; memoryMiB = 3 * 1024; }
      && of 8 14 == { cpuMillis = 16000; memoryMiB = 10 * 1024; }
      && of 24 30 == { cpuMillis = 48000; memoryMiB = 26 * 1024; }
      # 12,288 MiB and 4 cores, the VM's own 256 MiB on top: on the 33 GB
      # box beside a 5 GiB, 5 core computer, never on the 16 GB one
      && (12288 + 256) + (5 * 1024 + 256) <= (of 24 30).memoryMiB
      && 4000 + 5000 <= (of 24 30).cpuMillis
      && 12288 + 256 > (of 8 14).memoryMiB;
    assert builtins.elem "commonty-compute-orders" big.systemd.services.commonty-control.serviceConfig.SupplementaryGroups;
    # the storage service hands the private network's attach socket to the
    # compute service's group: it must be in it to (release 0.36 was not)
    assert big.commonty.storage.networkAttachGroup == "commonty-compute";
    assert builtins.elem "commonty-compute" big.systemd.services.commonty-storage.serviceConfig.SupplementaryGroups;
    # and asks the compute service what a computer is doing, for its owner
    assert big.commonty.storage.computeNow == "/run/commonty-compute/now.sock";
    assert builtins.elem "commonty-compute-now" big.systemd.services.commonty-storage.serviceConfig.SupplementaryGroups;
    assert !small.commonty.compute.enable && !arm.commonty.compute.enable;
    assert !(builtins.elem "compute" small.commonty.control.capabilities);
    assert (big.systemd.services ? commonty-compute-images) == ((pkgs.lib.importJSON ../core/compute/images/pin.json).revision != null);
    # both image builders built (and so shellchecked), with their word on
    # each build (os/services/images/say.nix)
    pkgs.writeText "ci-windows-lean-capability" (big.systemd.services.commonty-ci-images.serviceConfig.ExecStart
      + "\n" + big.systemd.services.commonty-compute-images.serviceConfig.ExecStart
      + "\n" + big.systemd.services.commonty-compute-images-pinned.serviceConfig.ExecStart);

  # what the builders write is what the control agent reads
  # (observe.rs, image_builds): each state, the reason cut to 200, an
  # image once ready staying ready when a newer build fails
  image-builds-say =
    pkgs.runCommand "image-builds-say" { nativeBuildInputs = [ pkgs.jq ]; } ''
      export HOME=$TMPDIR
      sed "s#/var/lib/commonty-image-builds#$TMPDIR/builds#" > say.sh <<'EOS'
      ${import ../os/services/images/say.nix "ci"}
      EOS
      . ./say.sh
      say nixos building
      jq -e '.image == "commonty/nixos" and .use == "ci" and .state == "building" and .reason == "" and (.at | type == "number")' builds/ci-nixos.json
      kept nixos failed "the build failed"
      jq -e '.state == "failed" and .reason == "the build failed"' builds/ci-nixos.json
      say nixos ready
      kept nixos failed "$(printf 'x%.0s' $(seq 300))"
      jq -e '.state == "ready" and (.reason | startswith("a newer build: x")) and (.reason | length) == 200' builds/ci-nixos.json
      kept windows-lean cannot "the box has no Windows licence of its own"
      jq -e '.state == "cannot"' builds/ci-windows-lean.json
      [ "$(stat -c %a builds/ci-nixos.json)" = 644 ]
      # a build waits for memory only while computers run
      echo "MemAvailable: 4194304 kB" > mem
      systemctl() { return 0; }
      MEMINFO=mem room 3
      if MEMINFO=mem room 4; then exit 1; fi
      systemctl() { return 3; }
      MEMINFO=mem room 40
      # an image of another revision, or of none noted, is taken away; the
      # pinned one stays, whatever a release gone back to put there between
      cat > pinned.sh <<'EOS'
      ${import ../os/services/compute/pinned.nix}
      EOS
      . ./pinned.sh
      dir=$TMPDIR/images; mkdir $dir; touch v1 v2
      rev=aaaa
      if unpinned games; then exit 1; fi
      ln -s $PWD/v1 $dir/games.qcow2
      unpinned games
      [ ! -L $dir/games.qcow2 ]
      [ -e v1 ]
      ln -s $PWD/v1 $dir/games.qcow2
      built games
      if unpinned games; then exit 1; fi
      [ -e $dir/games.qcow2 ]
      ln -sfn $PWD/v2 $dir/games.qcow2
      unpinned games
      ln -s $PWD/v2 $dir/games.qcow2
      built games
      rev=bbbb
      unpinned games
      [ ! -L $dir/games.qcow2 ]
      touch $out
    '';

  # the installer's look for newer firmware, against a stand-in for fwupd
  firmware =
    pkgs.runCommand "firmware-check"
      {
        nativeBuildInputs = [ pkgs.jq ];
        CHECK = ../os/installer/firmware.sh;
      }
      ''
        bash -eu ${./firmware.sh}
        touch $out
      '';

  arm = pkgs.writeText "arm-evaluates" (
    builtins.unsafeDiscardStringContext (evaluates "aarch64-linux")
  );

  # the unlock service, with signatures made by ssh-keygen itself; the
  # storage, alerts and mail services
  worker =
    pkgs.runCommand "unlock-worker-test"
      {
        nativeBuildInputs = [
          pkgs.openssh
          pkgs.nodejs
          # commonty.org's app/sign-sums.sh, run for real
          pkgs.minisign
          pkgs.python3
        ];
      }
      ''
        mkdir unlock alerts storage mail
        cp ${../workers/mail/worker.js} mail/worker.js
        cp ${../workers/mail/arc.js} mail/arc.js
        cp ${../workers/mail/push.js} mail/push.js
        cp ${../workers/mail/outside.js} mail/outside.js
        cp ${../workers/mail/outside.test.mjs} mail/outside.test.mjs
        cp ${../workers/mail/local.mjs} mail/local.mjs
        cp ${../workers/mail/relay.mjs} mail/relay.mjs
        cp ${../workers/mail/fixture.json} mail/fixture.json
        cp ${../workers/mail/worker.test.mjs} mail/worker.test.mjs
        cp ${../core/mail/box/tests/limits.json} mail/limits.json
        cp ${../workers/storage/worker.js} storage/worker.js
        cp ${../workers/storage/local.mjs} storage/local.mjs
        cp ${../workers/storage/fixture.json} storage/fixture.json
        cp ${../workers/storage/worker.test.mjs} storage/worker.test.mjs
        cp ${../workers/storage/socket.mjs} storage/socket.mjs
        cp ${../workers/storage/socket.test.mjs} storage/socket.test.mjs
        cp ${../core/storage/store/tests/chains.json} storage/chains.json
        cp ${../workers/unlock/worker.js} unlock/worker.js
        cp ${../workers/unlock/worker.test.mjs} unlock/worker.test.mjs
        cp ${../workers/alerts/worker.js} alerts/worker.js
        cp ${../workers/alerts/local.mjs} alerts/local.mjs
        cp ${../workers/alerts/worker.test.mjs} alerts/worker.test.mjs
        HOME=$TMPDIR node --test unlock/worker.test.mjs alerts/worker.test.mjs storage/worker.test.mjs storage/socket.test.mjs mail/worker.test.mjs mail/outside.test.mjs
        # the daily Cloudflare budget (docs/internal/cloudflare-budget.md): the
        # Workers above run a synthetic day; the rates it reads from the source
        mkdir -p budget repo/core/control/worker/src repo/core/control/agent/src repo/core/storage/net/src \
          repo/core/accounts/worker/src repo/os/base/disks/unlock repo/os/base/alerts repo/os/services/mail \
          repo/app/device/src repo/app/git/src repo/app/core/src repo/workers/storage repo/workers/alerts repo/workers/unlock \
          repo/fleet repo/docs/internal
        cp ${../workers/budget/budget.mjs} budget/budget.mjs
        cp ${../workers/budget/measure.mjs} budget/measure.mjs
        cp ${../workers/budget/budget.test.mjs} budget/budget.test.mjs
        cp ${../core/control/worker/src/glue.rs} repo/core/control/worker/src/glue.rs
        cp ${../core/control/worker/src/cost.rs} repo/core/control/worker/src/cost.rs
        cp ${../core/control/worker/src/network.rs} repo/core/control/worker/src/network.rs
        cp ${../core/accounts/worker/src/guestbook.rs} repo/core/accounts/worker/src/guestbook.rs
        cp ${../core/control/agent/src/v2runtime.rs} repo/core/control/agent/src/v2runtime.rs
        cp ${../core/storage/net/src/removed.rs} repo/core/storage/net/src/removed.rs
        cp ${../core/storage/net/src/relay_budget.rs} repo/core/storage/net/src/relay_budget.rs
        cp ${../core/accounts/worker/src/allowance.rs} repo/core/accounts/worker/src/allowance.rs
        cp ${../core/accounts/worker/src/answers.rs} repo/core/accounts/worker/src/answers.rs
        cp ${../core/accounts/worker/src/mailside.rs} repo/core/accounts/worker/src/mailside.rs
        cp ${../os/base/disks/unlock/default.nix} repo/os/base/disks/unlock/default.nix
        cp ${../os/base/alerts/default.nix} repo/os/base/alerts/default.nix
        cp ${../os/services/mail/default.nix} repo/os/services/mail/default.nix
        cp ${../app/device/src/online.rs} repo/app/device/src/online.rs
        cp ${../app/git/src/ci.rs} repo/app/git/src/ci.rs
        cp ${../app/device/src/net.rs} repo/app/device/src/net.rs
        cp ${../app/core/src/sync.rs} repo/app/core/src/sync.rs
        cp ${../workers/storage/worker.js} repo/workers/storage/worker.js
        cp ${../workers/alerts/worker.js} repo/workers/alerts/worker.js
        cp ${../workers/unlock/worker.js} repo/workers/unlock/worker.js
        cp ${../fleet/workers.json} repo/fleet/workers.json
        cp ${../docs/internal/cloudflare-budget.md} repo/docs/internal/cloudflare-budget.md
        HOME=$TMPDIR REPO=$PWD/repo node --test budget/budget.test.mjs
        # the app's asset links, beside the file the Worker must match
        mkdir -p links/workers/assetlinks links/app/android links/app/authn/src
        cp ${../workers/assetlinks/worker.js} links/workers/assetlinks/worker.js
        cp ${../workers/assetlinks/worker.test.mjs} links/workers/assetlinks/worker.test.mjs
        cp ${../workers/assetlinks/deploy.sh} links/workers/assetlinks/deploy.sh
        cp ${../app/authn/src/lib.rs} links/app/authn/src/lib.rs
        cp ${../app/android/assetlinks.json} links/app/android/assetlinks.json
        HOME=$TMPDIR node --test links/workers/assetlinks/worker.test.mjs
        # commonty.org: built from its pages, the docs and the app's fonts
        mkdir -p site/workers/site site/docs site/app
        cp -r ${../workers/site}/. site/workers/site/
        cp -r ${../docs/guide} site/docs/guide
        cp -r ${../docs/policies} site/docs/policies
        cp -r ${../app/web} site/app/web
        mkdir -p site/app/tauri site/app/android
        cp ${../app/sign-sums.sh} site/app/sign-sums.sh
        # /add leads into the app: the Android links file, one copy
        cp ${../app/android/assetlinks.json} site/app/android/assetlinks.json
        cp ${../app/tauri/tauri.conf.json} site/app/tauri/tauri.conf.json
        chmod -R u+w site
        HOME=$TMPDIR REQUIRE_MINISIGN=1 node --test site/workers/site/worker.test.mjs
        # crash reports (docs/design/app.md, Crash reports): the shape the app
        # holds them to, never an IP address kept, gone before 90 days
        mkdir -p crash/workers/crash crash/workers/unlock crash/app/core/src
        cp ${../workers/crash/worker.js} crash/workers/crash/worker.js
        cp ${../workers/crash/local.mjs} crash/workers/crash/local.mjs
        cp ${../workers/crash/worker.test.mjs} crash/workers/crash/worker.test.mjs
        cp ${../workers/crash/deploy.sh} crash/workers/crash/deploy.sh
        cp ${../workers/unlock/worker.js} crash/workers/unlock/worker.js
        cp ${../app/core/src/crash_fixture.json} crash/app/core/src/crash_fixture.json
        HOME=$TMPDIR node --test crash/workers/crash/worker.test.mjs
        touch $out
      '';

  # the storage layer's unit, property, crash and simulation tests
  storage = pkgs.callPackage ../core/storage/package.nix { runTests = true; };
  # the same with home-loss protection, which a release does not have yet
  storage-with-protection = (withProtection pkgs).callPackage ../core/storage/package.nix {
    runTests = true;
  };
  # the release before's boxes and client beside this tree's, on the same disks
  storage-released = import ./storage/released.nix { inherit pkgs; };
  # the speed targets one machine can measure, each against a yardstick
  # measured in the same run (core/storage/BENCHMARKS.md)
  storage-speed = pkgs.callPackage ../core/storage/package.nix { speedTests = true; };
  # device backups' engine: snapshots, trees, image streams, used-block maps
  # checked against each filesystem's own tools, retention, checks, the erase
  # permit (docs/design/device-backups.md)
  backup = pkgs.callPackage ../core/backup/package.nix { runTests = true; };

  # a disk in use is never written over, and one that was put back starts by UEFI
  backup-whole-disk = vm "backup" "whole-disk" { timeout = 1200; };
  # a filesystem stopped for a still point goes on whatever happens to who stopped it
  backup-freeze = vm "backup" "freeze" { timeout = 900; };
  # a disk in use saved as it was at one moment, with every filesystem in order
  backup-running = vm "backup" "running" { timeout = 1200; };

  # accounts: the core's unit and property tests, the Worker's logic, the client
  accounts = pkgs.callPackage ../core/accounts/package.nix { runTests = true; };
  # the users Worker as Cloudflare runs it: the wasm builds
  accounts-worker = pkgs.callPackage ../core/accounts/worker.nix { };

  # buckets: the S3 interface, and the AWS CLI, rclone and restic against it
  # (docs/design/buckets.md)
  buckets = pkgs.callPackage ../core/buckets/package.nix { runTests = true; };

  # mail: the rules' property tests, sealing and opening, the box's fetcher
  mail = pkgs.callPackage ../core/mail/package.nix { runTests = true; };
  # Photos' rules: fingerprints, kept originals, the timeline index (docs/design/photos.md)
  photos = pkgs.callPackage ../core/photos/package.nix { runTests = true; };
  # Movies' rules: names, the library, TMDB's months, progress, who sees a
  # library and which boxes convert it (docs/design/movies.md)
  movies = pkgs.callPackage ../core/movies/package.nix { runTests = true; };
  # Music's rules: the tag reader, albums and artists, rights in a shared
  # library, history and playlist matching (docs/design/music.md)
  music = pkgs.callPackage ../core/music/package.nix { runTests = true; };
  # Pages' rules without the merge engine: levels and permission boundaries,
  # the signed update header, gaps and snapshot checks, formulas and views
  # (docs/design/pages.md)
  pages = pkgs.callPackage ../core/pages/package.nix { runTests = true; };
  # the live translator: its lines, what is final, what it promises the app
  # (docs/design/translator-live.md)
  translate = pkgs.callPackage ../core/translate/package.nix { runTests = true; };
  # its GPU kernels, right on a software Vulkan driver, and its processor's,
  # built for Arm and emulated
  translate-kernels = pkgs.callPackage ../core/translate/native/ggml/package.nix { };
  translate-kernels-cpu = pkgs.callPackage ../core/translate/native/ggml/package.nix { cpu = true; };
  # and its libraries for phones; the one that hears people talk has no way to
  # a network (core/translate/native/offline.sh)
  translate-android = android.translate;
  translate-listen = android.listen;
  # game servers' rules: the catalogue, the settings form, who may do what,
  # chipping in, auto-stop (docs/design/games.md)
  games = pkgs.callPackage ../core/games/package.nix { runTests = true; };
  # Projects' core: the merge rule, role judging, guests' issues into
  # triage, numbers from blocks, timer rules, the filter language
  # (docs/design/projects.md, Threats and tests)
  projects = pkgs.callPackage ../core/projects/package.nix { runTests = true; };
  # Commonty AI: the runtime and its model store, the engine and its process
  # with small models, routing, providers, chat and the endpoint's shapes
  # (docs/design/ai.md)
  ai = pkgs.callPackage ../core/ai/package.nix { runTests = true; };
  # a game server's VM image evaluates: the runner, SteamCMD, Wine and the
  # runtimes eggs call (building it is the image's own job)
  games-guest = pkgs.writeText "games-guest" (
    builtins.unsafeDiscardStringContext
      (import (pkgs.path + "/nixos") {
        system = pkgs.stdenv.hostPlatform.system;
        configuration = {
          imports = [ ../core/games/guest.nix ];
        };
      }).config.system.build.toplevel.drvPath
  );

  # git: the rules' property tests, the records, stock git end to end
  git = pkgs.callPackage ../core/git/package.nix { runTests = true; };

  # the admin's command and the box agent: their unit tests
  cli = pkgs.callPackage ../core/cli/package.nix { runTests = true; };
  # GitHub's build provenance as boxes and the controller check it
  provenance = pkgs.callPackage ../core/updates/provenance/package.nix { };
  # the app's crates' tests on Linux, and its configuration audit
  # (the sign-in test runs the admin's command beside the app's devices)
  app = pkgs.callPackage ../app/package.nix {
    runTests = true;
    commonty = pkgs.callPackage ../core/cli/package.nix { };
    commontyGit = pkgs.callPackage ../core/git/package.nix { testing = true; };
  };

  # hostile HTML in the window's mail frame (part of `app`, and alone here:
  # the walk runs in app.yml, this did not)
  app-mail-frame = self.checks.${pkgs.stdenv.hostPlatform.system}.app.entries.mail-frame;
  # no window command reads a member's files unlisted (part of `app` too)
  app-audit = self.checks.${pkgs.stdenv.hostPlatform.system}.app.entries.audit;

  # the update replay rules' tests
  updates =
    let
      rust = import ../core/rust.nix {
        inherit pkgs;
        lib = pkgs.lib;
      };
    in
    (rust.tested (rust.workspace { }).workspaceMembers.commonty-updates-core).test;

  # the app for Android, as phones install it (unsigned; app/android.nix)
  android-apk = android.release;
  # installed and started on an Android 13 emulator, then walked through
  # signing in and the phone's screens (tests/android/walk.sh)
  android-vm =
    pkgs.runCommand "commonty-android-walk"
      {
        requiredSystemFeatures = [ "kvm" ];
        nativeBuildInputs = [ pkgs.nodejs ];
      }
      ''
        bash ${./android/walk.sh} ${android.check}/commonty.apk ${android.emulatorSdk} \
          ${android.testDistributor}/distributor.apk ${../workers} ${./android/push.mjs} ${./android/feed-note.mjs} ${./android/signin.sh} ${./android/after.sh} \
          ${pkgs.callPackage ../core/accounts/package.nix { }}/bin/commonty-users-local ${./android/emulator.sh} ${./android/phone.sh} > $out
      '';
  # and started on an Android TV emulator (tests/android/tv.sh)
  android-tv-vm = pkgs.runCommand "commonty-android-tv" { requiredSystemFeatures = [ "kvm" ]; } ''
    bash ${./android/tv.sh} ${android.check}/commonty.apk ${android.tvSdk} ${./android/emulator.sh}
    touch $out
  '';
  # clippy over the app's crates for the phone, as CI runs it for the others
  android-clippy = android.rustLib "arm64-v8a" { lint = true; };
  # the emulator test's build for a real phone (arm64), for what the emulator
  # cannot show: StrongBox, the camera, passkeys
  android-phone-apk = android.phone;

  # the Rust the proofs were extracted from is the Rust in this tree: each
  # SOURCE_HASHES (proofs/code/record-source.sh) against the files, without Lean
  control = pkgs.callPackage ../core/control/package.nix { runTests = true; };
  compute = pkgs.callPackage ../core/compute/package.nix { runTests = true; };
  # Monty's decision-model evaluation: the set, the scorer and the gate on the recorded line, the benchmark's harness
  monty-eval = pkgs.callPackage ./monty/package.nix { runTests = true; };
  # iroh between real sockets: direct, through a box relay, strangers refused
  transport = pkgs.callPackage ../core/transport/package.nix { runTests = true; };
  # the live change feed: signals, following, between boxes, wakes, revocation
  feed = pkgs.callPackage ../core/feed/package.nix { runTests = true; };
  # calendar: times over every zone, repeats, calendar files, reminders
  calendar = pkgs.callPackage ../core/calendar/package.nix { runTests = true; };
  # contacts: vCard files in and out, names in order, likely doubles
  contacts = pkgs.callPackage ../core/contacts/package.nix { runTests = true; };
  # friends: the list, and what travels between two people
  people = pkgs.callPackage ../core/people/package.nix { runTests = true; };
  # and whole, over two made-up members, the real users Worker and a made-up clock
  friends-whole = pkgs.callPackage ./friends-whole { };
  # what an app publishes to Monty: manifest, state, index, validators, the contract kit
  monty-api = pkgs.callPackage ../core/monty/api/package.nix { runTests = true; };
  # Monty's one registry: every app's manifest together, the absent apps quiet
  monty-all = pkgs.callPackage ../core/monty/all/package.nix { runTests = true; };
  # popups and what floats beside a button fit what is in them, at five sizes
  # of a real Chromium's window (tests/window/popups.mjs)
  popups-window = inBrowser "popups-window" [ ] ''
    node ${./window}/popups.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # his corner in a real Chromium: tucked, not one pixel of him, and brought
  # back by mouse, keyboard and touch (tests/window/corner.mjs)
  monty-corner = inBrowser "monty-corner" [ ] ''
    node ${./window/corner.mjs} ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the sidebar's tree in a real Chromium: keys, presses and drags, in Docs and
  # in Git (tests/window/tree.mjs)
  tree-window = inBrowser "tree-window" [ ] ''
    node ${./window}/tree.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # Photos at a phone's and a window's sizes in a real Chromium: its photos
  # show below the menu (tests/window/photos.mjs)
  photos-window = inBrowser "photos-window" [ ] ''
    node ${./window}/photos.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # Photos used every day: through the library, taken back, many at once
  # (tests/window/photos-everyday.mjs)
  photos-everyday-window = inBrowser "photos-everyday-window" [ ] ''
    node ${./window}/photos-everyday.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the text read in a photo, taken and used (tests/window/photos-words.mjs)
  photos-words-window = inBrowser "photos-words-window" [ ] ''
    node ${./window}/photos-words.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the text in an open picture or a scanned page of any app (tests/window/reading.mjs)
  reading-window = inBrowser "reading-window" [ ] ''
    node ${./window}/reading.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the file viewers in a real Chromium: parts drawn, compared, and their text
  # where they can't be (tests/window/previews.mjs)
  previews-window = inBrowser "previews-window" [ ] ''
    mkdir -p window web
    cp ${./window/corner.mjs} window/corner.mjs
    cp ${./window/previews.mjs} window/previews.mjs
    cp -r ${./web/preview} web/preview
    node window/previews.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # Docs in a real Chromium with the real guides: folders fold, a guide has the
  # window's width, results are short and open (tests/window/docs.mjs)
  docs-window = inBrowser "docs-window" [ ] ''
    node ${./window}/docs.mjs ${../app/web} ${../docs/guide} "$chromium" > log
    cat log
    mv log $out
  '';
  # a tooltip in a real Chromium: only of what is cut off, never the system's
  # own, and in the way of no click (tests/window/tips.mjs)
  tips-window = inBrowser "tips-window" [ ] ''
    node ${./window}/tips.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # every app's settings in a real Chromium at five widths: across the window,
  # sections side by side where two fit (tests/window/widths.mjs)
  widths-window = inBrowser "widths-window" [ ] ''
    node ${./window}/widths.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the app on a TV in a real Chromium, a TV's own engine: let in, gone through
  # and played by a remote's keys alone (tests/window/tv.mjs)
  tv-window = inBrowser "tv-window" [ pkgs.ffmpeg-headless ] ''
    ffmpeg -loglevel error -f lavfi -i testsrc2=s=320x180:r=12:d=400 -f lavfi -i sine=440:d=400 \
      -c:v libvpx-vp9 -deadline realtime -cpu-used 8 -b:v 150k -g 24 -c:a libopus -b:a 32k -movflags +faststart film.mp4
    node ${./window}/tv.mjs ${../app/web} "$chromium" film.mp4 > log
    cat log
    mv log $out
  '';
  # the text editor every app has, the whole of it in a real Chromium (its
  # parts: pageTests), Markdown in and out (tests/window/editor.mjs)
  editor-window = inBrowser "editor-window" [ ] ''
    node ${./window}/editor.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # Translate as every app has it, in a real Chromium, on a desktop and a phone
  # (tests/window/translate.mjs)
  translate-window = inBrowser "translate-window" [ ] ''
    node ${./window}/translate.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the browser extension in a real Chromium, a small set of its tests in four
  # browsers side by side, in a real Firefox (firefox.mjs), and its finder on every form of ours: under two
  # minutes. The app's side is the tests' own (tests/extension/stand-in.mjs), so
  # that no Rust is built and only a change to the extension runs it. The whole
  # set is run by hand (docs/design/extension.md, Tests)
  extension-window = inBrowser "extension-window" [ pkgs.openssl pkgs.geckodriver ] ''
    mkdir -p repo/tests repo/app/agent/src
    cp -r ${../app/extension} repo/app/extension
    cp -r ${./extension} repo/tests/extension
    cp ${../app/agent/src/browser.rs} repo/app/agent/src/browser.rs
    chmod -R u+w repo
    export PLAYWRIGHT=${pkgs.playwright-driver} CHROMIUM="$chromium"
    cd repo/tests/extension
    parts=()
    for part in 1 2 3 4; do
      timeout 110 node fill.mjs --quick --part $part/4 > part$part 2>&1 & parts+=($!)
    done
    timeout 110 node browser.mjs > part5 2>&1 & parts+=($!)
    FIREFOX=${pkgs.firefox-unwrapped}/bin/firefox timeout 110 node firefox.mjs --quick > part6 2>&1 & parts+=($!)
    ended=0
    for one in "''${parts[@]}"; do wait "$one" || ended=1; done
    cat part?
    [ "$ended" = 0 ]
    cat part? > $out
  '';
  # what Settings, Devices and the other W9 apps publish to Monty
  monty-w9 = pkgs.callPackage ../core/monty/w9/package.nix { runTests = true; };
  # the tests beside the window's scripts (app/web/**/*.test.mjs), all in one:
  # pageTests, above. Four names of one build, as nixchecks.py lists them
  git-ui = pageTests;
  monty-ui = pageTests;
  monty-window = pageTests;
  monty-w9-ui = pageTests;
  # the apps' pages in a real Chromium, filled, empty, refused and not answered
  # yet: nothing blank, cut off or over anything else (tests/window/states)
  app-states = inBrowser "app-states" [ ] ''
    # the script in a message's frame, for Mail's states
    export MESSAGE_RS=${../app/core/src/message.rs}
    # two apps side by side, the longest first; each one's words together
    one() {
      mkdir "$2"
      HOME=$PWD/$2 node "$1" ${../app/web} "$chromium" > "$2.log" 2>&1 || touch "$2.failed"
      echo "== $2, $SECONDS s"
      cat "$2.log"
    }
    export -f one
    ls -S ${./window}/states/*.mjs | xargs -P 2 -I{} bash -c 'one {} "$(basename {} .mjs)"'
    failed=$(find . -maxdepth 1 -name '*.failed')
    if [ -n "$failed" ]; then
      echo "not as they should be: $failed"
      exit 1
    fi
    cat *.log > $out
  '';
  # Monty's docs knowledge: the help bundle, chunks, the on-device index, docs.search, its evaluation
  monty-docs = pkgs.callPackage ../core/monty/docs/package.nix { runTests = true; };
  # what Projects publishes to Monty: manifest, state, index, phrasings
  projects-monty = pkgs.callPackage ../core/projects/monty/package.nix { runTests = true; };
  # what Pages publishes to Monty: manifest, state, index, phrasings
  pages-monty = pkgs.callPackage ../core/pages/monty/package.nix { runTests = true; };
  # what Passwords, Music, Dictation and the AI app publish to Monty
  monty-w8 = pkgs.callPackage ../core/monty/w8/package.nix { runTests = true; };
  # the private networks' rules, names, router and in-app stack
  network = pkgs.callPackage ../core/network/package.nix { runTests = true; };
  # the control Worker as Cloudflare runs it: the wasm builds
  control-worker = pkgs.callPackage ../core/control/worker.nix { };
  # every installed box's system evaluates, its assertions holding (nothing built)
  boxes = pkgs.writeText "boxes" (
    builtins.concatStringsSep "\n" (
      map (c: builtins.unsafeDiscardStringContext c.config.system.build.toplevel.drvPath) (
        builtins.attrValues self.nixosConfigurations
      )
    )
  );
  ci-engine = pkgs.callPackage ../core/ci/engine.nix { };
  # the runner images' definitions evaluate (building them is each image's own job)
  ci-images =
    let
      toplevel =
        file:
        builtins.unsafeDiscardStringContext
          (import (pkgs.path + "/nixos") {
            system = pkgs.stdenv.hostPlatform.system;
            configuration = {
              imports = [ file ];
            };
          }).config.system.build.toplevel.drvPath;
    in
    pkgs.writeText "ci-images" ''
      nixos ${toplevel ../core/ci/guest.nix}
      commonty ${toplevel ../core/ci/images/commonty.nix}
      android ${toplevel ../core/ci/images/android.nix}
      ubuntu ${toplevel ../core/ci/images/ubuntu.nix}
    '';
  # People: the page, a name, somebody taken out, and "Same person?"
  # (tests/window/photos-people.mjs)
  photos-people-window = inBrowser "photos-people-window" [ ] ''
    node ${./window}/photos-people.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # photos found by what they show, and how far the look at them is
  # (tests/window/photos-looks.mjs)
  photos-looks-window = inBrowser "photos-looks-window" [ ] ''
    node ${./window}/photos-looks.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the one search at a phone's and a window's sizes in a real Chromium: the
  # header's chips, and results as one types (tests/window/one_search.mjs)
  search-window = inBrowser "search-window" [ ] ''
    node ${./window}/one_search.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the file viewers in a real Chromium: parts drawn, compared, and their text
  # where they can't be (tests/window/previews.mjs)
  previews-window = inBrowser "previews-window" [ ] ''
    mkdir -p window web
    cp ${./window/corner.mjs} window/corner.mjs
    cp ${./window/previews.mjs} window/previews.mjs
    cp -r ${./web/preview} web/preview
    node window/previews.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # Docs in a real Chromium with the real guides: folders fold, a guide has the
  # window's width, results are short and open (tests/window/docs.mjs)
  docs-window = inBrowser "docs-window" [ ] ''
    node ${./window}/docs.mjs ${../app/web} ${../docs/guide} "$chromium" > log
    cat log
    mv log $out
  '';
  # a tooltip in a real Chromium: only of what is cut off, never the system's
  # own, and in the way of no click (tests/window/tips.mjs)
  tips-window = inBrowser "tips-window" [ ] ''
    node ${./window}/tips.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # every app's settings in a real Chromium at five widths: across the window,
  # sections side by side where two fit (tests/window/widths.mjs)
  widths-window = inBrowser "widths-window" [ ] ''
    node ${./window}/widths.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the app on a TV in a real Chromium, a TV's own engine: let in, gone through
  # and played by a remote's keys alone (tests/window/tv.mjs)
  tv-window = inBrowser "tv-window" [ pkgs.ffmpeg-headless ] ''
    ffmpeg -loglevel error -f lavfi -i testsrc2=s=320x180:r=12:d=400 -f lavfi -i sine=440:d=400 \
      -c:v libvpx-vp9 -deadline realtime -cpu-used 8 -b:v 150k -g 24 -c:a libopus -b:a 32k -movflags +faststart film.mp4
    node ${./window}/tv.mjs ${../app/web} "$chromium" film.mp4 > log
    cat log
    mv log $out
  '';
  # the text editor every app has, the whole of it in a real Chromium (its
  # parts: pageTests), Markdown in and out (tests/window/editor.mjs)
  editor-window = inBrowser "editor-window" [ ] ''
    node ${./window}/editor.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # Translate as every app has it, in a real Chromium, on a desktop and a phone
  # (tests/window/translate.mjs)
  translate-window = inBrowser "translate-window" [ ] ''
    node ${./window}/translate.mjs ${../app/web} "$chromium" > log
    cat log
    mv log $out
  '';
  # the browser extension in a real Chromium, a small set of its tests in four
  # browsers side by side, in a real Firefox (firefox.mjs), and its finder on every form of ours: under two
  # minutes. The app's side is the tests' own (tests/extension/stand-in.mjs), so
  # that no Rust is built and only a change to the extension runs it. The whole
  # set is run by hand (docs/design/extension.md, Tests)
  extension-window = inBrowser "extension-window" [ pkgs.openssl pkgs.geckodriver ] ''
    mkdir -p repo/tests repo/app/agent/src
    cp -r ${../app/extension} repo/app/extension
    cp -r ${./extension} repo/tests/extension
    cp ${../app/agent/src/browser.rs} repo/app/agent/src/browser.rs
    chmod -R u+w repo
    export PLAYWRIGHT=${pkgs.playwright-driver} CHROMIUM="$chromium"
    cd repo/tests/extension
    parts=()
    for part in 1 2 3 4; do
      timeout 110 node fill.mjs --quick --part $part/4 > part$part 2>&1 & parts+=($!)
    done
    timeout 110 node browser.mjs > part5 2>&1 & parts+=($!)
    FIREFOX=${pkgs.firefox-unwrapped}/bin/firefox timeout 110 node firefox.mjs --quick > part6 2>&1 & parts+=($!)
    ended=0
    for one in "''${parts[@]}"; do wait "$one" || ended=1; done
    cat part?
    [ "$ended" = 0 ]
    cat part? > $out
  '';
  # what Settings, Devices and the other W9 apps publish to Monty
  monty-w9 = pkgs.callPackage ../core/monty/w9/package.nix { runTests = true; };
  # the tests beside the window's scripts (app/web/**/*.test.mjs), all in one:
  # pageTests, above. Four names of one build, as nixchecks.py lists them
  git-ui = pageTests;
  monty-ui = pageTests;
  monty-window = pageTests;
  monty-w9-ui = pageTests;
  # the apps' pages in a real Chromium, filled, empty, refused and not answered
  # yet: nothing blank, cut off or over anything else (tests/window/states)
  app-states = inBrowser "app-states" [ ] ''
    # the script in a message's frame, for Mail's states
    export MESSAGE_RS=${../app/core/src/message.rs}
    # two apps side by side, the longest first; each one's words together
    one() {
      mkdir "$2"
      HOME=$PWD/$2 node "$1" ${../app/web} "$chromium" > "$2.log" 2>&1 || touch "$2.failed"
      echo "== $2, $SECONDS s"
      cat "$2.log"
    }
    export -f one
    ls -S ${./window}/states/*.mjs | xargs -P 2 -I{} bash -c 'one {} "$(basename {} .mjs)"'
    failed=$(find . -maxdepth 1 -name '*.failed')
    if [ -n "$failed" ]; then
      echo "not as they should be: $failed"
      exit 1
    fi
    cat *.log > $out
  '';
  # Monty's docs knowledge: the help bundle, chunks, the on-device index, docs.search, its evaluation
  monty-docs = pkgs.callPackage ../core/monty/docs/package.nix { runTests = true; };
  # what Projects publishes to Monty: manifest, state, index, phrasings
  projects-monty = pkgs.callPackage ../core/projects/monty/package.nix { runTests = true; };
  # what Pages publishes to Monty: manifest, state, index, phrasings
  pages-monty = pkgs.callPackage ../core/pages/monty/package.nix { runTests = true; };
  # what Passwords, Music, Dictation and the AI app publish to Monty
  monty-w8 = pkgs.callPackage ../core/monty/w8/package.nix { runTests = true; };
  # the private networks' rules, names, router and in-app stack
  network = pkgs.callPackage ../core/network/package.nix { runTests = true; };
  # the control Worker as Cloudflare runs it: the wasm builds
  control-worker = pkgs.callPackage ../core/control/worker.nix { };
  # every installed box's system evaluates, its assertions holding (nothing built)
  boxes = pkgs.writeText "boxes" (
    builtins.concatStringsSep "\n" (
      map (c: builtins.unsafeDiscardStringContext c.config.system.build.toplevel.drvPath) (
        builtins.attrValues self.nixosConfigurations
      )
    )
  );
  ci-engine = pkgs.callPackage ../core/ci/engine.nix { };
  # the runner images' definitions evaluate (building them is each image's own job)
  ci-images =
    let
      toplevel =
        file:
        builtins.unsafeDiscardStringContext
          (import (pkgs.path + "/nixos") {
            system = pkgs.stdenv.hostPlatform.system;
            configuration = {
              imports = [ file ];
            };
          }).config.system.build.toplevel.drvPath;
    in
    pkgs.writeText "ci-images" ''
      nixos ${toplevel ../core/ci/guest.nix}
      commonty ${toplevel ../core/ci/images/commonty.nix}
      android ${toplevel ../core/ci/images/android.nix}
      ubuntu ${toplevel ../core/ci/images/ubuntu.nix}
    '';
  ci = pkgs.callPackage ../core/ci/package.nix { runTests = true; };

  proofs-current =
    let
      listed =
        lean: src:
        let
          root = toString ../.;
          files = builtins.sort builtins.lessThan (
            map (p: pkgs.lib.removePrefix "${root}/" (toString p)) (
              pkgs.lib.filesystem.listFilesRecursive (../. + "/${src}")
            )
          );
        in
        {
          inherit lean src;
          now = pkgs.lib.concatMapStrings (f: "${builtins.hashFile "sha256" (../. + "/${f}")}  ${f}\n") files;
          then' = builtins.readFile (../. + "/proofs/code/${lean}/SOURCE_HASHES");
        };
      stale = builtins.filter (c: c.now != c.then') [
        (listed "core-lean" "core/storage/core/src")
        (listed "accounts-lean" "core/accounts/core/src")
        (listed "mail-lean" "core/mail/core/src")
        (listed "control-lean" "core/control/core/src")
        (listed "ci-lean" "core/ci/core/src")
        (listed "updates-lean" "core/updates/core/src")
        (listed "records-lean" "core/records/rules/src")
      ];
    in
    if stale == [ ] then
      pkgs.runCommand "proofs-current" { } "touch $out"
    else
      throw "the Rust changed since the proofs were extracted (run proofs/code/extract-*.sh): ${
        toString (map (c: "${c.src} (proofs/code/${c.lean})") stale)
      }";

  # Cargo.nix is what `nix run .#cargo-nix` makes now, byte for byte:
  # versions, checksums and each crate's features (a rebase that kept another
  # branch's Cargo.nix dropped features once and only a build found it).
  # crate2nix is nixpkgs' (the flake's pin), the crates Cargo.lock's, vendored.
  # No binary a box ships is built with a feature that is for tests alone
  # (core/rust.nix, testOnly), nor any feature named for tests: each box
  # program and every crate it is built from
  shipped-features =
    let
      inherit (pkgs) lib;
      rust = import ../core/rust.nix { inherit pkgs lib; };
      members = (rust.workspace { }).workspaceMembers;
      crates = lib.unique (
        lib.concatMap (n: [ members.${n}.build ] ++ members.${n}.build.completeDeps) rust.shipped
      );
      named = f: builtins.match "(.*[-_])?(test|tests|testing|test-util|test-utils)([-_].*)?" f != null;
      bad = lib.concatMap (
        c:
        map (f: "${c.crateName} ${c.version}: ${f}") (
          lib.filter (f: named f || lib.elem f (rust.testOnly.${c.crateName} or [ ])) (c.crateFeatures or [ ])
        )
      ) crates
      # what the programs share is libraries' features: of our own crates each
      # has what it asks for alone (core/rust.nix)
      ++ lib.concatMap (
        p:
        let
          own = b: lib.listToAttrs (
            map (c: lib.nameValuePair c.crateName (lib.sort lib.lessThan c.crateFeatures)) (
              lib.filter (c: members ? ${c.crateName}) ([ b ] ++ b.completeDeps)
            )
          );
          alone = own members.${p}.alone;
        in
        lib.mapAttrsToList (n: f: "${p} alone builds ${n} with [${toString (alone.${n} or [ ])}], the box's with [${toString f}]") (
          lib.filterAttrs (n: f: f != alone.${n} or null) (own members.${p}.build)
        )
      ) rust.shipped;
    in
    pkgs.runCommand "shipped-features" { } (
      if bad == [ ] then
        "echo '${toString (builtins.length crates)} crates, no feature for tests' > $out"
      else
        "echo 'a box binary is built with features for tests:'; printf '  %s\\n' ${lib.escapeShellArgs bad}; exit 1"
    );

  cargo-nix =
    let
      vendor = pkgs.rustPlatform.importCargoLock { lockFile = ../Cargo.lock; };
      rust = import ../core/rust.nix {
        inherit pkgs;
        inherit (pkgs) lib;
      };
    in
    pkgs.runCommand "cargo-nix-current" { nativeBuildInputs = [ pkgs.crate2nix pkgs.cargo ]; } ''
      cp -r ${rust.manifests} src
      chmod -R u+w src
      cd src
      export CARGO_HOME=$TMPDIR/cargo-home
      mkdir -p $CARGO_HOME
      cat > $CARGO_HOME/config.toml <<EOF
      [source.crates-io]
      replace-with = "vendored-sources"
      [source.vendored-sources]
      directory = "${vendor}"
      [net]
      offline = true
      EOF
      crate2nix generate
      if ! diff -u ${../Cargo.nix} Cargo.nix > $TMPDIR/diff; then
        head -60 $TMPDIR/diff
        echo "Cargo.nix is not what crate2nix makes from Cargo.lock (run: nix run .#cargo-nix)"
        exit 1
      fi
      touch $out
    '';

  # boxes in two homes, a laptop and the storage Worker: files kept, repaired, checked
  # every subtest runs now (the liar and box removal pass): about 25 minutes on the laptop
  storage-boxes = vm "storage" "storage" { timeout = 1800; };
  storage-retention = vm "storage" "retention" { timeout = 900; };
  # one box with four data disks beside one with one; a disk pulled out
  storage-disks = vm "storage" "disks" { timeout = 1200; };
  # three homes: the account protected, and kept so with a home gone (GitHub: five 2 GiB VMs)
  storage-protected = vm "storage" "protected" { timeout = 1200; };
  # boxes of the release before (flake.nix, released) and of this one together, under either Worker
  # Every wait of mixed.py at its longest is far more than a CI job holds:
  #     720 s  before the first box is lost: 120 + 300 + 300
  #   4,700 s  the released Worker: 4 boxes lost, each 800 + 300, and 300
  #   5,420 s  this Worker: 720 for the boxes to connect, and the same
  #   6,800 s  two updates: 900, 2 boxes lost and 300 each
  #  35,200 s  up to 8 more losses in each of those 4 turns, 1,100 each
  # 52,840 s. Each wait ends the test by itself; this is what a job of 150
  # minutes (vm.yml) has left after some 20 of building, with room
  storage-mixed = vm "storage" "mixed" { timeout = 6000; };
  # a retained copy is reclaimed once its pin has expired, by signed time moved on 91 days
  storage-expiry = vm "storage" "expiry" { timeout = 1500; };
  # two boxes behind two NATs: direct after punching, a box relay, then Cloudflare
  transport-nat = vm "transport" "nat" { timeout = 900; };
  # four boxes in two NAT homes, no Worker and no controller: copies placed in
  # different homes, a site kept up through any front door while a copy's box
  # is stopped, copies beating with the Cloudflare relay blocked
  transport-copies = vm "transport" "copies" { timeout = 900; };
  # a member's private network across two homes: VMs, a database standby,
  # devices, a guest, a stranger and a removed member
  network-vm = vm "network" "privnet" { timeout = 1200; };
  # a box of this release beside one of the release before over the feed: a
  # record early for good never costs them their link
  network-mixed-feed = vm "network" "mixed-feed" { timeout = 900; };
  # the same machines, measured: reads in the house against plain TCP, a movie
  # starting, a device catching up after a week (storage/BENCHMARKS.md)
  storage-speed-net = vm "storage" "speed-net" { timeout = 1200; };

  # a message into the hold, sealed, taken by a box, opened by the member
  mail-vm = vm "mail" "mail-vm" { };

  # a game server's VM: the runner installs, configures, runs, saves and stops a stand-in game
  games-vm = vm "games" "games-vm" { };
  # mods in a server's VM: files and ids, and nothing out of the game's folder
  games-mods-vm = vm "games" "games-mods-vm" { };
  # a server made by box release 0.48 rebuilt on this one: all of it there, cut short too
  games-rebuild-vm = vm "games" "games-rebuild-vm" { timeout = 1800; };

  # a box serving a public repository, cloned over HTTP from another machine
  git-vm = vm "git" "git-vm" { };
  # the box's git service sees only what it serves
  git-reach = vm "git" "git-reach" { };
  control-vm = vm "control" "control-vm" { };
  # the live controller, and the released one, open the state this one writes
  # and carry on: the way back when this one is broken (docs/design/
  # addresses.md, Mixed releases). Their code with one test of ours beside it
  control-way-back =
    let
      into =
        name: tree:
        let
          rust = import "${tree}/core/rust.nix" { inherit pkgs; inherit (pkgs) lib; };
          worker = pkgs.runCommand "controller-${name}-with-our-state" { } ''
            mkdir -p $out/tests
            cp -r ${tree}/core/control/worker/{Cargo.toml,src} $out/
            cp ${./control/way-back.rs} $out/tests/opens.rs
            cp ${../core/control/worker/tests/way-back/state.json} $out/tests/state.json
          '';
        in
        (rust.tested
          (rust.workspace {
            commonty-control-core = "${tree}/core/control/core";
            commonty-control-worker = worker;
          }).workspaceMembers.commonty-control-worker
        ).test;
    in
    pkgs.linkFarm "control-way-back" (pkgs.lib.mapAttrs into { live = inputs.controller; inherit (inputs) released; });
  # a job on each engine a box runs Linux jobs on (docs/design/ci.md, VM
  # engines): Cloud Hypervisor, the default, and QEMU
  ci-vm = vm "ci" "ci-vm" { helpers = [ ./ci/attempt.py ]; timeout = 900; };
  ci-vm-qemu = vm "ci" "ci-vm-qemu" { helpers = [ ./ci/attempt.py ]; timeout = 900; script = "ci-vm"; };
  # a thin overlay per job: a 256 GiB image on a box giving 64 GiB, and a job
  # writing past its scratch stopped
  ci-vm-thin = vm "ci" "ci-vm-thin" { helpers = [ ./ci/attempt.py ]; timeout = 1200; };
  ci-vm-thin-qemu = vm "ci" "ci-vm-thin-qemu" { helpers = [ ./ci/attempt.py ]; timeout = 1200; script = "ci-vm-thin"; };
  # an outbound job reaches the internet and nothing of the box or its LAN
  ci-egress = vm "ci" "ci-egress" { helpers = [ ./ci/attempt.py ]; timeout = 900; };
  ci-egress-qemu = vm "ci" "ci-egress-qemu" { helpers = [ ./ci/attempt.py ]; timeout = 900; script = "ci-egress"; };
  # a hosted VM's traffic: the internet only (docs/design/compute.md)
  compute-egress = vm "compute" "compute-egress" { timeout = 900; };
  # a real computer booted from the controller's orders, checked from inside
  compute-boot = vm "compute" "compute-boot" { timeout = 2400; };
  # computers beside the real storage service, its router and attach socket
  compute-storage = vm "compute" "compute-storage" { timeout = 1800; };
  # each conversion on a box its own user, reaching no other (docs/design/movies.md, Playing)
  movies-convert-vm = vm "movies" "convert-vm" { };
  # the same job in the Commonty image
  ci-vm-commonty = vm "ci" "ci-vm-commonty" { helpers = [ ./ci/attempt.py ]; timeout = 1800; script = "ci-vm"; };
  # the Ubuntu image's root and engine wrapper, on a plain machine
  ci-ubuntu-root = vm "ci" "ci-ubuntu-root" { timeout = 1200; };
  # the same job in the Ubuntu image
  ci-vm-ubuntu = vm "ci" "ci-vm-ubuntu" { helpers = [ ./ci/attempt.py ]; timeout = 1800; script = "ci-vm"; };
  # the same job in the full Ubuntu image (laptop: the image builds on the data disk)
  ci-vm-ubuntu-full = vm "ci" "ci-vm-ubuntu-full" { helpers = [ ./ci/attempt.py ]; timeout = 2400; script = "ci-vm"; };
  # the runner images, built
  # the self-test guest (the ci-vm test's), as a box builds it
  ci-image-nixos = pkgs.callPackage ../core/ci/image.nix { inherit inputs; };
  # the remote computers' NixOS image, as a box that hosts computers builds
  # it (os/services/compute/images.nix, from core/compute/images/pin.json)
  compute-image-nixos = pkgs.callPackage ../core/compute/images { inherit inputs; };
  # a game server's: the game guest on a computer's image
  compute-image-games = pkgs.callPackage ../core/compute/images { inherit inputs; os = "games"; };
  ci-image-commonty = pkgs.callPackage ../core/ci/image.nix {
    inherit inputs;
    configuration = ../core/ci/images/commonty.nix;
    diskSize = 12288;
    name = "commonty-ci-commonty";
  };
  ci-image-ubuntu-slim = pkgs.callPackage ../core/ci/image.nix {
    inherit inputs;
    configuration = ../core/ci/images/ubuntu.nix;
    diskSize = 20480;
    name = "commonty-ci-ubuntu-slim";
  };
  # GitHub's full ubuntu-24.04, replayed from its lock (core/ci/images/ubuntu-full)
  ci-image-ubuntu-full = (pkgs.callPackage ../core/ci/images/ubuntu-full { }).image;
  # its network: recorded, locked and replayed alike, offline
  ci-image-replay = (pkgs.callPackage ../core/ci/images/ubuntu-full { }).replayTest;
  # the Windows guest's executor and engine, cross-built (core/ci/images/windows)
  ci-windows-guest = pkgs.callPackage ../core/ci/images/windows/guest.nix { };
  # what a box runs to build its Windows image (core/ci/images/windows/build.sh)
  ci-windows-builder = (pkgs.callPackage ../core/ci/images/windows { }).build;
  # the search that keeps the box's product key out of its Windows image
  ci-windows-scan = (pkgs.callPackage ../core/ci/images/windows { }).scanTest;
  # the lean Windows image (core/ci/images/windows-lean): its recorder, and
  # the box's builder (os/services/ci/images.nix, image `windows-lean`),
  # there once the lock is
  ci-windows-lean-record = (pkgs.callPackage ../core/ci/images/windows-lean { }).record;
  ci-windows-lean-builder =
    let lean = pkgs.callPackage ../core/ci/images/windows-lean { };
    in if lean.build == null then pkgs.runCommand "ci-windows-lean-no-lock-yet" { } "touch $out" else lean.build;
  # GitHub's whole Windows tool set, a later option built on no box: its
  # recorder (core/ci/images/windows-full)
  # lean given: callPackage would otherwise fill it with pkgs.lean, a derivation
  ci-windows-full-record = (pkgs.callPackage ../core/ci/images/windows-full { lean = false; }).record;
  ci-image-android = pkgs.callPackage ../core/ci/image.nix {
    inherit inputs;
    configuration = ../core/ci/images/android.nix;
    diskSize = 40960;
    name = "commonty-ci-android";
  };
  # a private job through storage, from the app's side to the box's agent,
  # run by the installed executor (docs/design/ci.md, Carrying a private job)
  # a Windows job (an evaluation image added to the store by hand)
  ci-vm-windows = vm "ci" "ci-vm-windows" { helpers = [ ./ci/attempt.py ]; timeout = 3600; };
  # the same job's disks, kept for a run one level down (inside the test VM
  # QEMU's AHCI crashes once nested Windows resets its port): the fixture's
  # read-output then checks what the guest wrote (tests/ci/windows-one-level.sh)
  ci-vm-windows-disks = vm "ci" "ci-vm-windows" { helpers = [ ./ci/attempt.py ]; timeout = 1200; env = { keepDisks = 1; }; };
  ci-windows-one-level =
    let
      firmware = (pkgs.callPackage ../core/ci/images/windows { }).firmware;
      fixture = pkgs.callPackage ../core/ci/package.nix { testing = true; };
    in
    pkgs.writeShellScript "ci-windows-one-level" ''
      export QEMU_DIR=${pkgs.qemu_kvm}/bin OVMF_CODE=${firmware.code} OVMF_VARS=${firmware.vars} SWTPM=${firmware.swtpm}
      export FIXTURE=${fixture}/bin/commonty-ci-fixture PATH=${pkgs.lib.makeBinPath [ pkgs.coreutils ]}:$PATH
      exec ${pkgs.bash}/bin/bash ${./ci/windows-one-level.sh} "$@"
    '';
  private-ci-vm = vm "ci" "private-ci-vm" { timeout = 1200; };
  # a public job through the controller, from the device to a box no one
  # claimed (docs/design/ci.md, Carrying a public job)
  public-ci-vm = vm "ci" "public-ci-vm" { timeout = 1500; };

  access = vm "access" "access" { };
  secrets = vm "access" "secrets" { };
  install = vm "install" "install" { helpers = [ ./lib/installed.py ]; };
  # several data disks, each a pool of its own; one pulled out
  data-disks-2 = vm "disks" "data-disks-2" {
    helpers = [ ./lib/installed.py ];
    script = "data-disks";
  };
  # a data disk dying under a running box never holds up its shutdown
  dead-disk = vm "disks" "dead-disk" { };
  # a data disk unplugged and plugged in again is taken back without a restart
  disk-back = vm "disks" "disk-back" { };
  data-disks-3 = vm "disks" "data-disks-3" {
    helpers = [ ./lib/installed.py ];
    script = "data-disks";
  };
  inherit enrolled;
  # one command, from a booted stick to a proven box
  whole = vm "install" "whole" {
    helpers = [ ./lib/installed.py ];
    timeout = 900;
  };
  # enrolled and restarted on a TPM with only the older measurements
  sha1 = vm "install" "sha1" {
    helpers = [ ./lib/installed.py ];
    timeout = 900;
  };
  alerts = fromEnrolled "alerts" "alerts" [ ];
  # a runaway service shed under real pressure while the core runs on; the
  # ZFS cache cap; the software watchdog where there is no other
  memory-vm = fromEnrolled "memory" "memory-vm" [ ./alerts/reporting.py ];
  # a hung kernel restarted by the machine's watchdog, and reported
  watchdog-vm = fromEnrolled "memory" "watchdog-vm" [ ./alerts/reporting.py ];
  unlock = fromEnrolled "disks" "unlock" [ ];
  releases-switch = fromEnrolled "updates" "releases-switch" [ ./updates/releases.py ];
  # six restarts through the watchdog and the early boot: about 1,100 s on an
  # idle laptop, so 1,200 s left no room for a loaded one
  releases-restart = fromEnrolledFor 1800 "updates" "releases-restart" [ ./updates/releases.py ];
  # the admin's `commonty update`: outside the window, and still going back
  releases-now = fromEnrolled "updates" "releases-now" [ ./updates/releases.py ];
  # boxes taking a release in order, through the alerts service's own code
  rollout = fromEnrolled "updates" "rollout" [ ./updates/releases.py ];
}
