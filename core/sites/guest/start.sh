# The rest of what runs in the VM of a site's server (core/sites/image.nix), as
# its first process: nothing but the server, and the VM's vsock port passed on
# to it once it listens. When the server ends, so does the VM: it is not started
# again here, the box does that for the next visitor.
B=/busybox
# what is written is in memory and gone with the VM
$B mount -t tmpfs -o nodev,nosuid,mode=755,size=80% tmpfs /srv
$B mount -t tmpfs -o nodev,nosuid,mode=1777,size=80% tmpfs /tmp
$B mkdir -m 1777 /dev/shm
$B ln -s /proc/self/fd /dev/fd
$B install -d -o site -g site -m 700 /srv/site /srv/home
$B chown nobody /dev/vsock
$B hostname site
$B ip link set lo up
ulimit -n 65536

# an ordinary user, who can become nobody else
as() { u=$1; shift; exec setpriv --reuid "$u" --regid "$u" --clear-groups --no-new-privs --bounding-set=-all -- "$@"; }
export PATH=/bin
(
  # short of memory, it is the server that ends
  echo 1000 > /proc/self/oom_score_adj
  export HOME=/srv/home PORT=3000 NODE_ENV=production NIX_LD=/lib/ld.so NIX_LD_LIBRARY_PATH=/lib
  as site sh /serve
) < "$1" > /dev/null 2>&1 &
server=$!
# The box takes the server for up once the VM takes a connection: so none is
# taken before the server does. After the server's last byte nothing is waited for
(
  until $B nc -z 127.0.0.1 3000; do $B sleep 0.02; done
  as nobody socat -t 0 VSOCK-LISTEN:8080,fork,max-children=256,backlog=128 TCP:127.0.0.1:3000
) < /dev/null > /dev/null 2>&1 &
wait $server
$B poweroff -f
