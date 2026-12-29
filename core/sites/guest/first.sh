#!/busybox sh
# The first program in the VM of a site's server (core/sites/image.nix): finds
# its system and goes on in it. When anything here fails, the VM ends, and the
# box hears so at once.
B=/busybox
$B mount -t proc -o hidepid=2 proc /proc
$B mount -t sysfs sys /sys
$B mount -t devtmpfs dev /dev
for m in @modules@; do $B modprobe $m || $B poweroff -f; done
# the archive's disk has a name, the system's has none
for d in /sys/block/vd*; do
  if [ "$($B cat $d/serial)" = commonty-site ]; then site=/dev/${d##*/}; else system=/dev/${d##*/}; fi
done
$B mount -t erofs -o ro,nodev,nosuid "$system" /system || $B poweroff -f
for m in proc sys dev; do $B mount -o move /$m /system/$m; done
exec $B chroot /system /busybox sh /start "$site" || $B poweroff -f
