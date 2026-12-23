#!/usr/bin/env bash
# apt-get update on a GitHub runner from Ubuntu's own archive only. The image
# comes with third-party lists (packages.microsoft.com and others) that our
# jobs install nothing from; one of them answering 403 or unsigned failed
# every apt-get update (app, linux, 2026-12-21). They are set aside first.
# A silent mirror is given up on in seconds, here and in every later apt-get
# of the job; a slow one (a runner's Azure mirror gave 438 kB/s) after
# APT_LIMIT seconds, for the next on the image's mirror list.
set -euo pipefail
etc=${APT_ETC:-/etc/apt}
limit=${APT_LIMIT:-120}
sudo mkdir -p "$etc/sources.list.d.unused" "$etc/apt.conf.d"
for f in "$etc"/sources.list.d/*; do
  [ -e "$f" ] || continue
  case "$(basename "$f")" in
    ubuntu.sources | ubuntu.list) ;;
    *) sudo mv "$f" "$etc/sources.list.d.unused/" ;;
  esac
done
printf '%s\n' 'Acquire::http::Timeout "15";' 'Acquire::https::Timeout "15";' 'Acquire::Retries "3";' |
  sudo tee "$etc/apt.conf.d/99ci-timeouts" >/dev/null
update() { sudo timeout "$1" apt-get -o APT::Update::Error-Mode=any update; }
update "$limit" && exit 0
echo "::warning::apt-get update failed or was slow; the next mirror first"
# the image's list has Azure's first: put it last
[ ! -f "$etc/apt-mirrors.txt" ] || sudo sed -i '/azure\./s/priority:[0-9]*/priority:9/' "$etc/apt-mirrors.txt"
update $((limit * 3))
