# The slim Ubuntu image (`runs-on: ubuntu-slim`):
# GitHub's ubuntu-slim recipe (actions/runner-images, images/ubuntu-slim: its
# apt list and tools) as an Ubuntu 24.04 root, built reproducibly: every
# package from a dated Ubuntu snapshot and every tool from a pinned download,
# so two boxes build the same bytes. The NixOS guest boots it; the job's
# engine runs inside the Ubuntu root (a chroot with the guest's store, the
# job's directory and the executor's files bound in), so steps see Ubuntu's
# /usr, apt, sudo and the tools at GitHub's paths.
{ pkgs, lib, ... }:
let
  # every package from the snapshot, or the same file from Launchpad (ubuntu-fetch.nix)
  vm = pkgs.vmTools.override { fetchurl = pkgs.callPackage ./ubuntu-fetch.nix { }; };
  # images/ubuntu-slim/ubuntu-slim-Readme.md, "Installed apt packages"
  # (image 20261129.67.1), and what its build scripts install from apt; upx
  # is upx-ucl in noble, and p7zip-rar (multiverse, non-free) is left out
  slim = [
    "acl" "apt-utils" "autoconf" "automake" "bc" "binutils" "bzip2" "ca-certificates"
    "coreutils" "curl" "dbus" "dnsutils" "dpkg" "dpkg-dev" "fakeroot" "file" "findutils"
    "flex" "fonts-noto-color-emoji" "ftp" "g++" "gcc" "gnupg2" "haveged" "iproute2"
    "iputils-ping" "jq" "libnss3-tools" "libsqlite3-dev" "libssl-dev" "libtool"
    "libyaml-dev" "locales" "lz4" "lzma" "make" "mercurial" "net-tools" "netcat-openbsd"
    "openssh-client" "p7zip-full" "parallel" "patchelf" "pigz" "pkg-config"
    "pollinate" "python-is-python3" "rpm" "rsync" "shellcheck" "sqlite3" "ssh" "sshpass"
    "sudo" "systemd-coredump" "tar" "telnet" "texinfo" "time" "tk" "tree" "tzdata" "unzip"
    "upx-ucl" "wget" "xvfb" "xz-utils" "zip" "zsync"
    # install-git.sh, install-git-lfs.sh, install-python.sh, install-pipx-packages.sh,
    # install-docker-cli.sh, install-zstd.sh, configure-apt.sh
    "git" "git-lfs" "git-ftp" "python3" "python3-pip" "python3-venv" "pipx" "docker.io"
    "docker-buildx" "docker-compose-v2" "zstd" "lsb-release" "gnupg" "software-properties-common"
    # the Azure CLI's package needs these from Ubuntu
    "libbz2-1.0" "libffi8" "libssl3t64" "libuuid1" "zlib1g"
  ];
  fetch = url: hash: pkgs.fetchurl { inherit url hash; };
  tools = {
    node = fetch "https://nodejs.org/dist/v24.23.0/node-v24.23.0-linux-x64.tar.xz"
      "sha256-L8Ihh/8PhBQgYRErs0+o4fUWEXLwc1uKqYukWRf6I2k=";
    gh = fetch "https://github.com/cli/cli/releases/download/v2.106.1/gh_2.106.1_linux_amd64.tar.gz"
      "sha256-G7qxpwBsiC3PtynqSN1ZKViwpoGzjaJmkgGPlBlVJm0=";
    yq = fetch "https://github.com/mikefarah/yq/releases/download/v4.54.3/yq_linux_amd64"
      "sha256-EpU0YBhxU47+C6TF5io0+x1fRpvLl1xP3etGfYKXSXM=";
    pwsh = fetch "https://github.com/PowerShell/PowerShell/releases/download/v7.6.10/powershell-7.6.10-linux-x64.tar.gz"
      "sha256-4mHKvJHHipr+jR5fJHMasNOCBHNasuyUsK9VECZS4Q0=";
    azcopy = fetch "https://github.com/Azure/azure-storage-azcopy/releases/download/v10.34.2/azcopy_linux_amd64_10.34.2.tar.gz"
      "sha256-Nsh1hBrfUSL87YWh5tLPe6bqmkSJcia9QSFgm1fdFrk=";
    bicep = fetch "https://github.com/Azure/bicep/releases/download/v0.49.2/bicep-linux-x64"
      "sha256-CrnekMJJPyBvgoG650+e4tXtNgVUjasa30H+8YXh98U=";
    aws = fetch "https://awscli.amazonaws.com/awscli-exe-linux-x86_64-2.43.4.zip"
      "sha256-plSFDSNPy47Srs1qZZ4DBGVekfOmonZ/33FKJAb/0NA=";
    gcloud = fetch "https://dl.google.com/dl/cloudsdk/channels/rapid/downloads/google-cloud-cli-594.0.1-linux-x86_64.tar.gz"
      "sha256-j8eY/QY4QoVR+AJ3pWgRLQivz5yv2WfRzzmuCRjfKh0=";
    az = pkgs.fetchurl {
      name = "azure-cli.deb";
      url = "https://packages.microsoft.com/repos/azure-cli/pool/main/a/azure-cli/azure-cli_2.93.0-1~noble_amd64.deb";
      hash = "sha256-pu0+LT7KM8bjtA0FNNRgcEigLWVhkqzO/LeIHOhnkSQ=";
    };
  };
  # In the VM tests' build (core/test-build) these images are named to sort
  # before the Rust crates: Nix starts what is ready in name order, and the
  # root builds on one CPU while the crates can spread over the rest. A box's
  # image keeps its own names, so its derivations do not change
  first =
    drv:
    if pkgs ? commontyTestBuild then
      pkgs.lib.overrideDerivation drv (old: { name = "0-${old.name}"; })
    else
      drv;
  disk = first (vm.diskImageFuns.ubuntu2404x86_64 {
    extraPackages = slim;
    size = 16384;
    memSize = 2048;
    # noble's / is merged into /usr (/sbin is a link to usr/sbin, where the
    # installer finds start-stop-daemon), but a few packages still carry
    # ./sbin or ./bin as directories: unpack them through the links, as dpkg
    # itself does, rather than over them
    createRootFS = vm.defaultCreateRootFS + ''
      mkdir -p /mnt/usr/bin /mnt/usr/sbin /mnt/usr/lib /mnt/usr/lib64
      ln -s usr/bin /mnt/bin
      ln -s usr/sbin /mnt/sbin
      ln -s usr/lib /mnt/lib
      ln -s usr/lib64 /mnt/lib64
      mkdir -p /tmp/usrmerge
      cat > /tmp/usrmerge/dpkg-deb <<'EOF'
      #!${pkgs.bash}/bin/sh
      if [ "$1" = --extract ]; then
        ${pkgs.dpkg}/bin/dpkg-deb --fsys-tarfile "$2" | ${pkgs.gnutar}/bin/tar -x --keep-directory-symlink -C "$3"
      else
        exec ${pkgs.dpkg}/bin/dpkg-deb "$@"
      fi
      EOF
      chmod +x /tmp/usrmerge/dpkg-deb
      export PATH=/tmp/usrmerge:$PATH
    '';
  });
  root = first (vm.runInLinuxImage (pkgs.stdenv.mkDerivation ({
    name = "ubuntu-slim-root";
    diskImage = disk;
    diskImageFormat = "qcow2";
    memSize = 4096;
    buildCommand = ''
      set -e
      export DEBIAN_FRONTEND=noninteractive
      # configure-environment.sh, configure-image-data-file.sh
      cat >> /etc/environment <<EOF
      ImageOS=ubuntu24
      ImageVersion=commonty-slim
      ACTIONS_RUNNER_ACTION_ARCHIVE_CACHE=/opt/actionarchivecache
      AGENT_TOOLSDIRECTORY=/opt/hostedtoolcache
      RUNNER_TOOL_CACHE=/opt/hostedtoolcache
      EOF
      mkdir -p /opt/hostedtoolcache /opt/actionarchivecache /usr/local/bin /usr/local/lib
      locale-gen en_US.UTF-8 C.UTF-8
      # install-nodejs.sh: the toolset's default (24) in /usr/local
      tar -xJf ${tools.node} -C /usr/local --strip-components=1 \
        --exclude='*/CHANGELOG.md' --exclude='*/README.md' --exclude='*/LICENSE'
      # install-github-cli.sh, install-yq.sh, install-bicep.sh
      tar -xzf ${tools.gh} -C /usr/local --strip-components=1 --wildcards '*/bin/gh'
      install -m755 ${tools.yq} /usr/local/bin/yq
      install -m755 ${tools.bicep} /usr/local/bin/bicep
      # install-azcopy.sh
      mkdir -p /opt/azcopy && tar -xzf ${tools.azcopy} -C /opt/azcopy --strip-components=1
      ln -s /opt/azcopy/azcopy /usr/local/bin/azcopy && ln -s azcopy /usr/local/bin/azcopy10
      # install-powershell.sh
      mkdir -p /opt/microsoft/powershell/7 && tar -xzf ${tools.pwsh} -C /opt/microsoft/powershell/7
      chmod +x /opt/microsoft/powershell/7/pwsh && ln -s /opt/microsoft/powershell/7/pwsh /usr/bin/pwsh
      # install-aws-tools.sh
      mkdir -p /opt/aws-installer && cd /opt/aws-installer && ${pkgs.unzip}/bin/unzip -q ${tools.aws}
      ./aws/install -i /usr/local/aws-cli -b /usr/local/bin
      cd / && find /opt/aws-installer -delete
      # install-google-cloud-cli.sh
      tar -xzf ${tools.gcloud} -C /usr/lib
      for t in gcloud gsutil bq; do ln -s /usr/lib/google-cloud-sdk/bin/$t /usr/local/bin/$t; done
      # install-azure-cli.sh
      dpkg -i ${tools.az}
      # GitHub's runner user: passwordless sudo, uid 1001
      useradd -m -u 1001 -s /bin/bash runner
      echo 'runner ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/runner && chmod 440 /etc/sudoers.d/runner
      # cleanup.sh, and what would differ between two builds or two jobs
      find /var/lib/apt/lists /var/cache/apt/archives /var/log /root/.cache -mindepth 1 -delete 2>/dev/null || true
      find /etc/ssh -name 'ssh_host_*' -delete
      find / -xdev -path /nix -prune -o -name __pycache__ -type d -prune -exec find {} -delete \;
      find /var/lib/systemd/random-seed /var/cache/ldconfig/aux-cache -delete 2>/dev/null || true
      : > /etc/machine-id
      ln -sf /etc/machine-id /var/lib/dbus/machine-id
      # the root as a read-only squashfs with every time zeroed
      mkdir -p $out
      env -u SOURCE_DATE_EPOCH ${pkgs.squashfsTools}/bin/mksquashfs / $out/root.sqfs -one-file-system -no-progress -comp zstd \
        -all-time 0 -mkfs-time 0 -no-exports -no-xattrs \
        -e nix proc sys dev tmp build run
    '';
  }
  # the build VM has one CPU unless asked: mksquashfs then compresses the root
  # on one. A VM test's build asks (core/test-build); what a box builds is as
  # it was
  // lib.optionalAttrs (pkgs ? commontyTestBuild) { enableParallelBuilding = true; })));
  # GitHub's ubuntu-24.04 carries an NDK, which workflows that say
  # runs-on: ubuntu-24.04 read at ANDROID_NDK_LATEST_HOME; the version the
  # app is built with (app/android.nix)
  ndkVersion = "28.2.13676358";
  ndk = "${(pkgs.androidenv.composeAndroidPackages {
    includeNDK = true;
    ndkVersions = [ ndkVersion ];
  }).androidsdk}/libexec/android-sdk/ndk/${ndkVersion}";
  # the engine, inside the Ubuntu root: the store, the executor's files and
  # the job's directory bound in at the same paths
  enter = pkgs.writeShellScript "ubuntu-enter" ''
    set -eu
    exec ${pkgs.util-linux}/bin/unshare --mount --propagation private ${pkgs.bash}/bin/bash -euc '
      r=/ubuntu
      b() { [ -e "$1" ] || return 0; mkdir -p "$r$1"; ${pkgs.util-linux}/bin/mount --rbind "$1" "$r$1"; }
      # /etc/commonty-ci links into /etc/static
      for d in /nix /proc /sys /dev /etc/static /etc/nix /etc/commonty-ci /var/lib/commonty-ci /var/cache/commonty; do b "$d"; done
      mkdir -p "$r/tmp" "$r/run"
      ${pkgs.util-linux}/bin/mount -t tmpfs -o mode=1777 tmpfs "$r/tmp"
      ${pkgs.util-linux}/bin/mount -t tmpfs tmpfs "$r/run"
      cp -L /etc/resolv.conf "$r/etc/resolv.conf"
      dir=$1; shift
      exec ${pkgs.coreutils}/bin/chroot "$r" ${pkgs.coreutils}/bin/env -C "$dir" "$@"
    ' ubuntu-enter "$PWD" "$@"
  '';
in
{
  imports = [ ../guest.nix ];
  boot.growPartition = true;
  boot.kernelModules = [ "squashfs" "overlay" "loop" ];
  # the root read-only from the image, the job's changes on its own disk
  systemd.services.ubuntu-root = {
    wantedBy = [ "multi-user.target" ];
    before = [ "commonty-ci-guest.service" ];
    requiredBy = [ "commonty-ci-guest.service" ];
    serviceConfig = { Type = "oneshot"; RemainAfterExit = true; };
    path = [ pkgs.util-linux ];
    script = ''
      mkdir -p /run/ubuntu-lower /var/lib/ubuntu/upper /var/lib/ubuntu/work /ubuntu
      mount -t squashfs -o loop,ro ${root}/root.sqfs /run/ubuntu-lower
      mount -t overlay overlay -o lowerdir=/run/ubuntu-lower,upperdir=/var/lib/ubuntu/upper,workdir=/var/lib/ubuntu/work /ubuntu
    '';
  };
  # the SDK is unfree, as in images/android.nix
  nixpkgs.config.allowUnfree = true;
  nixpkgs.config.android_sdk.accept_license = true;
  commonty.ciGuest = {
    env = { ANDROID_NDK_HOME = ndk; ANDROID_NDK_ROOT = ndk; ANDROID_NDK_LATEST_HOME = ndk; };
    wrapEngine = enter;
    pathFirst = [ "/usr/local/sbin" "/usr/local/bin" "/usr/sbin" "/usr/bin" "/sbin" "/bin" ];
  };
  system.extraDependencies = [ root ndk ];
}
