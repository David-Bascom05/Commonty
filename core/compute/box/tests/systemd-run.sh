#!/bin/sh
# A stand-in systemd-run for tests/again.rs, with only the shell's own words:
# a disk holds the backing file it was made with, qemu-img says that of it,
# and a VM that comes up is a line in `up`, its system disk's. A file `no-disk`
# or `no-vm` beside `state` fails that step. Called as mkfs.fat (`-C`), it
# makes the seed's empty image
if [ "$1" = -C ]; then
  : > "$4"
  exit
fi
for a; do
  case $a in --property=ReadWritePaths=*) p=${a#--property=ReadWritePaths=} ;; esac
done
disks=${p% *}
vm=${p#* }
at=${disks%/state/computers/*}
while [ "$1" != -- ]; do shift; done
shift 2
case $1 in
create)
  backing=
  while [ $# -gt 2 ]; do
    [ "$1" != -b ] || backing=$2
    shift
  done
  if [ -e "$at/no-disk" ]; then
    echo half > "$1"
    echo "no space left" >&2
    exit 1
  fi
  echo "$backing" > "$1"
  ;;
info)
  for a; do
    case $a in *file.filename=*) f=${a#*file.filename=} ;; esac
  done
  read -r backing < "${f%%,*}"
  [ -z "$backing" ] || backing=",\"backing-filename\":\"$backing\""
  echo "{\"format\":\"qcow2\"$backing}"
  ;;
*)
  [ ! -e "$at/no-vm" ] || exit 1
  read -r backing < "$disks/root.qcow2"
  echo "$backing" >> "$at/up"
  : > "$vm/qmp.sock"
  ;;
esac
