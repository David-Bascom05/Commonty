# The system a site's server runs in (docs/design/sites.md, A site with a
# server): one for all of them, never written, started anew each time. A
# visitor waits for it, so it is only what a server needs: a kernel the box
# starts by itself, a first program that loads five modules, and a disk with
# Node and the few programs a start command may use. No other service, no
# network, no login, no key.
{ pkgs, inputs }:
let
  inherit (pkgs) lib;
  inherit (pkgs.stdenv) hostPlatform;
  # a box's own (os/base/system/kernel.nix)
  kernel = inputs.kernel.legacyPackages.${hostPlatform.system}.linux_6_18;
  names = [
    "virtio_pci"
    "virtio_blk"
    "virtio_balloon"
    "vmw_vsock_virtio_transport"
    "erofs"
  ];
  modules = pkgs.makeModulesClosure {
    kernel = lib.getOutput "modules" kernel;
    firmware = pkgs.emptyDirectory;
    rootModules = names;
  };
  busybox = "${pkgs.pkgsStatic.busybox}/bin/busybox";
  first = pkgs.replaceVars ./guest/first.sh { modules = toString names; };
  programs = pkgs.buildEnv {
    name = "site-guest-programs";
    pathsToLink = [ "/bin" ];
    paths = with pkgs; [
      # what the workflow builds with (core/ci/images/ubuntu.nix)
      nodejs_24
      bashNonInteractive
      coreutils
      findutils
      gnugrep
      gnused
      gnutar
      gzip
      jq
      socat
      util-linuxMinimal
    ];
  };
  # for programs that packages bring built for other systems (nix-ld)
  libraries = pkgs.buildEnv {
    name = "site-guest-libraries";
    pathsToLink = [ "/lib" ];
    paths = map lib.getLib (
      with pkgs;
      [
        stdenv.cc.cc
        openssl
        zlib
        zstd
      ]
    );
    postBuild = "ln -s ${pkgs.stdenv.cc.bintools.dynamicLinker} $out/lib/ld.so";
  };
  loader = "/${
    if hostPlatform.isx86_64 then "lib64/ld-linux-x86-64.so.2" else "lib/ld-linux-aarch64.so.1"
  }";
in
pkgs.runCommand "commonty-site-guest"
  {
    nativeBuildInputs = with pkgs; [
      cpio
      erofs-utils
      kmod
      xz
    ];
    closure = pkgs.closureInfo {
      rootPaths = [
        programs
        libraries
        pkgs.nix-ld
      ];
    };
  }
  ''
    mkdir $out
    cp ${kernel}/${hostPlatform.linux-kernel.target} $out/kernel

    # what the kernel starts with
    mkdir -p first/{proc,sys,dev,system,lib}
    cp ${busybox} first/busybox
    cp ${first} first/init
    chmod +x first/init
    cp -r --no-preserve=mode ${modules}/lib/modules first/lib/modules
    find first/lib -name '*.ko.xz' -exec xz -d {} +
    depmod -b first ${kernel.modDirVersion}
    find first -exec touch -hd @1 {} +
    (cd first && find . -print0 | sort -z | cpio --null -o -H newc --reproducible --quiet) > $out/first

    # its disk
    mkdir -p system/{proc,sys,dev,srv,tmp,etc,usr,lib64,lib,nix/store}
    xargs cp -a --reflink=auto -t system/nix/store < $closure/store-paths
    ln -s ${programs}/bin system/bin
    ln -s /bin system/usr/bin
    ln -s ${libraries}/lib/* system/lib/
    ln -sfn ${pkgs.nix-ld}/libexec/nix-ld system${loader}
    cp ${busybox} system/busybox
    cp ${./guest/start.sh} system/start
    cp ${./guest/serve.sh} system/serve
    printf '%s\n' root:x:0:0::/:/bin/sh site:x:1000:1000::/srv/home:/bin/sh nobody:x:65534:65534::/:/bin/sh > system/etc/passwd
    printf '%s\n' root:x:0: site:x:1000: nobody:x:65534: > system/etc/group
    echo '127.0.0.1 localhost site' > system/etc/hosts
    chmod -R u+w system/etc
    mkfs.erofs --quiet -zlz4hc,12 -C65536 -T1 --all-root -U 00000000-0000-0000-0000-000000000001 $out/system system
    du -h $out/*
  ''
