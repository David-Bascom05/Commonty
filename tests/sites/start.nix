# Measures how soon a site's server answers, started in several ways.
{ pkgs, inputs }:
let
  lib = pkgs.lib;
  sys = (import ../../core/sites/image.nix { inherit pkgs inputs; }).passthru.system;
  c = sys.config;
  small = pkgs.makeInitrdNG or null;
  busybox = pkgs.pkgsStatic.busybox;
  socat = pkgs.pkgsStatic.socat;
  kernel = c.system.build.kernel;
  modules = c.system.modulesTree;
  init = pkgs.writeScript "init" ''
    #!/bin/busybox sh
    B=/bin/busybox
    $B mount -t proc proc /proc; $B mount -t sysfs sys /sys; $B mount -t devtmpfs dev /dev
    say() { echo "<5>site: $1" > /dev/kmsg; }
    say init
    D=/lib/modules/$($B uname -r)
    for m in virtio_pci virtio_blk erofs vmw_vsock_virtio_transport virtio_balloon; do $B modprobe $m; done
    say modules
    until [ -b /dev/vda2 ] && [ -b /dev/vdb ]; do $B sleep 0.01; done
    $B mkdir -p /nix/store /srv /tmp /run /etc
    $B mount -t erofs -o ro /dev/vda2 /nix/store
    $B ip link set lo up 2>/dev/null || $B ifconfig lo 127.0.0.1 up
    echo 'site:x:1000:1000::/srv:/bin/sh' > /etc/passwd; echo 'site:x:1000:' > /etc/group; echo '127.0.0.1 localhost' > /etc/hosts
    $B mkdir /srv/site; $B tail -c +8193 /dev/vdb | $B tar xz -C /srv/site 2>/dev/null
    $B chown -R 1000:1000 /srv
    say unpacked
    export PATH=${pkgs.nodejs_24}/bin:${pkgs.bash}/bin PORT=3000 HOME=/srv NODE_ENV=production
    (cd /srv/site; exec $B setuidgid 1000:1000 sh -c "''${COMMAND:-node server.js}") &
    until $B nc -z 127.0.0.1 3000 2>/dev/null; do $B sleep 0.01; done
    say listens
    exec /bin/socat VSOCK-LISTEN:8080,fork,reuseaddr TCP:127.0.0.1:3000
  '';
  initrd = pkgs.runCommand "initrd" { nativeBuildInputs = [ pkgs.cpio ]; } ''
    mkdir -p r/{bin,proc,sys,dev,lib/modules}; cd r
    cp ${busybox}/bin/busybox ${socat}/bin/socat bin/; cp ${init} init
    cp -rL --no-preserve=mode ${modules}/lib/modules/. lib/modules/
    chmod +x init bin/*
    find . | cpio -o -H newc --quiet > $out
  '';
in
pkgs.runCommand "sites-start" { requiredSystemFeatures = [ "kvm" ]; nativeBuildInputs = [ pkgs.python3 pkgs.cloud-hypervisor ]; } ''
  export IMAGE=${import ../../core/sites/image.nix { inherit pkgs inputs; }}/commonty-site-guest.raw
  export FIRMWARE=${pkgs.OVMF-cloud-hypervisor.fd}/FV/CLOUDHV.fd
  export KERNEL=${kernel}/bzImage VMLINUX=${kernel.dev or c.boot.kernelPackages.kernel.dev}/vmlinux
  export INITRD=${c.system.build.initialRamdisk}/initrd OWN=${initrd}
  export CMDLINE="init=${c.system.build.toplevel}/init ${toString c.boot.kernelParams}"
  ls -laL $IMAGE $KERNEL $VMLINUX $INITRD $OWN
  python3 ${./start.py} 2>&1 | tee $out
''
