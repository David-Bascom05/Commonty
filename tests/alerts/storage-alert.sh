# storage-alert.sh <report.sh> <commonty-storage-box.rs>: what the storage
# check says from a journal of the piece server's own lines
set -euo pipefail
# the lines are the ones the server writes
grep -qF 'eprintln!("repair (disk {d}): {}"' "$2"
grep -qF 'eprintln!("repair needs you (disk {d}): {asks}")' "$2"
sed -n '/^storage() {/,/^}/p' "$1" > storage.sh
journalctl() { printf '%b' "$JOURNAL"; }
alone() { return 1; }
check() { told="$2|${3:-}"; }
. ./storage.sh
expect() {
  JOURNAL=$1 told=
  storage
  [ "$told" = "$2" ] || { echo "from: $1"; echo "said: $told"; echo "not:  $2"; exit 1; }
}
R='repair (disk 0): 3 stripe(s): rebuilt 0, waiting 0, stuck 0, no room 0\n'
N='repair needs you (disk 0): home2 has not answered for 20 minutes. Your files still open.\n'
expect '' 'true|'
expect "$R" 'true|'
expect "$R$N" 'false|home2 has not answered for 20 minutes. Your files still open. '
# well again at the next round that needs nobody
expect "$R$N$R" 'true|'
# another disk's round does not take the first's word back, nor say it twice
D='repair (disk 1): 2 stripe(s): rebuilt 0\n'
expect "$R$N$D" 'false|home2 has not answered for 20 minutes. Your files still open. '
expect "$R$N${D}repair needs you (disk 1): home2 has not answered for 20 minutes. Your files still open.\n" 'false|home2 has not answered for 20 minutes. Your files still open. '
# what repair says between rounds is no round
expect "$R${N}repair for a silent box, disk 0: 3 stripe(s)\n" 'false|home2 has not answered for 20 minutes. Your files still open. '
echo ok
