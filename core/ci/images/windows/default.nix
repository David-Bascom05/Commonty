# The Windows runner image's builder (build.sh), with everything it needs
# but the media's licence: the box runs it (os/services/ci/images.nix), as
# root, so the image and the key it was installed with never enter the Nix
# store. `media` is Microsoft's ISO, downloaded from Microsoft only and
# checked by its SHA-256 (media.json); `evaluation` is Microsoft's
# evaluation media, for our own tests and never for jobs.
{ pkgs, lib }:
let
  media = lib.importJSON ./media.json;
  guest = pkgs.callPackage ./guest.nix { };
  # DIAG: OVMF with its debug log on port 0x402
  ovmf = (pkgs.OVMFFull.override { debug = true; }).fd;
  root = ''C:\ProgramData\Commonty\ci'';
  git = pkgs.fetchurl { inherit (media.git) url hash; name = "git-installer.exe"; };
  # PowerShell 7: the engine runs `shell: powershell` and `pwsh` steps with it
  pwsh = pkgs.fetchurl { inherit (media.pwsh) url hash; name = "pwsh.zip"; };
  payload = pkgs.runCommand "commonty-ci-windows-payload" { } ''
    mkdir -p $out/bin
    cp ${guest}/* $out/bin/
    cp ${./provision.ps1} $out/provision.ps1
    cp ${./boot.ps1} $out/boot.ps1
    cp ${./stage.ps1} $out/stage.ps1
    cp ${git} $out/git-installer.exe
    cp ${pwsh} $out/pwsh.zip
    cp ${pkgs.writeText "guest.json" (builtins.toJSON {
      engine = ''${root}\bin\wrkflw.exe'';
      git = ''C:\Program Files\Git\cmd\git.exe'';
      path = lib.concatStringsSep ";" [
        ''C:\Program Files\Git\cmd'' ''C:\Program Files\Git\bin'' ''C:\Program Files\Git\usr\bin''
        ''C:\Program Files\PowerShell\7''
        ''${root}\bin'' ''C:\Windows\System32'' ''C:\Windows'' ''C:\Windows\System32\WindowsPowerShell\v1.0''
      ];
      exporter = ''${root}\bin\commonty-ci-executor.exe'';
      artifacts = ''${root}\work\artifacts'';
    })} $out/guest.json
  '';
  # Microsoft's consumer media as Media Creation Tool makes it: the ESD from
  # Microsoft's catalog (products.xml) laid out as installation media by
  # wimlib, booting UEFI without "press any key" (Microsoft's own
  # efisys_noprompt.bin); the editions as one solid install.esd
  fromEsd = m: pkgs.runCommand "windows-media.iso" { nativeBuildInputs = [ pkgs.wimlib pkgs.xorriso ]; } ''
    esd=${pkgs.fetchurl { url = m.esd; inherit (m) hash; name = "windows.esd"; }}
    echo "${m.sha1}  $esd" | sha1sum -c -
    mkdir media
    wimlib-imagex apply $esd 1 media
    wimlib-imagex export $esd 2 media/sources/boot.wim --compress=LZX
    wimlib-imagex export $esd 3 media/sources/boot.wim --boot
    count=$(wimlib-imagex info $esd | sed -n 's/^Image Count: *//p')
    for i in $(seq 4 "$count"); do
      wimlib-imagex export $esd "$i" media/sources/install.esd --compress=LZMS --solid
    done
    xorriso -as mkisofs -iso-level 3 -J -joliet-long -D -N -relaxed-filenames -V CCCOMA_X64FRE_EN-US_DV9 \
      -eltorito-platform efi -e efi/microsoft/boot/efisys_noprompt.bin -no-emul-boot \
      -o $out media
  '';
  iso = m: if m ? esd then fromEsd m else pkgs.fetchurl { inherit (m) url hash name; };
  builder = name: m: pkgs.writeShellScript "commonty-ci-windows-${name}" ''
    export PATH=${lib.makeBinPath [ pkgs.bash pkgs.coreutils pkgs.python3 pkgs.gnugrep pkgs.gnused ]}:$PATH
    export ISO=${iso m} OVMF_CODE=${ovmf}/FV/OVMF_CODE.ms.fd OVMF_VARS=${ovmf}/FV/OVMF_VARS.ms.fd
    export SWTPM=${lib.getExe' pkgs.swtpm "swtpm"} QEMU_DIR=${pkgs.qemu_kvm}/bin MTOOLS=${pkgs.mtools}/bin
    export MKFS_VFAT=${pkgs.dosfstools}/bin/mkfs.vfat SOCAT=${lib.getExe pkgs.socat}
    export PAYLOAD=${payload} UNATTEND=${./autounattend.xml} EDITION=${lib.escapeShellArg (m.edition or "")}
    export GUESTFISH=${pkgs.libguestfs-with-appliance}/bin/guestfish SCAN=${./scan.py}
    export PRESS_KEY=${if m ? esd then "" else "1"}
    exec ${pkgs.bash}/bin/bash ${./build.sh} "$@"
  '';
  # scan.py on a dummy key: found as text and as UTF-16 (a registry hive's
  # form), with and without dashes, across a read boundary; not in a clean tree
  scanTest = pkgs.runCommand "windows-key-scan-test" { nativeBuildInputs = [ pkgs.python3 ]; } ''
    key=AAAAA-BBBBB-CCCCC-DDDDD-EEEEE
    printf %s $key > key
    mkdir -p clean/Windows hive text bare
    echo nothing > clean/Windows/a.txt
    python3 -c "import sys; open('hive/SOFTWARE','wb').write(b'x' * ((1 << 22) - 7) + '$key'.encode('utf-16-le'))"
    printf 'k=%s\n' $key > text/setupact.log
    printf %s AAAAABBBBBCCCCCDDDDDEEEEE > bare/f
    # a program carrying the key (as Windows' own carry its generic keys)
    mkdir -p program
    printf 'MZ%s' $key > program/winsetup.dll
    tar -C program -cf - . | python3 ${./scan.py} key
    tar -C clean -cf - . | python3 ${./scan.py} key
    for d in hive text bare; do
      if tar -C $d -cf - . | python3 ${./scan.py} key > found; then echo "missed $d"; exit 1; fi
      grep -q 'the product key is in' found
      if grep -q $key found; then echo "printed the key"; exit 1; fi
    done
    touch $out
  '';
in
{
  inherit guest payload scanTest;
  # the box's own: KEY=msdm
  build = builder "build" media.windows11;
  # Microsoft's evaluation media: KEY=none, tests only
  evaluation = builder "evaluation" media.evaluation;
  firmware = {
    code = "${ovmf}/FV/OVMF_CODE.ms.fd";
    vars = "${ovmf}/FV/OVMF_VARS.ms.fd";
    swtpm = lib.getExe' pkgs.swtpm "swtpm";
  };
}
