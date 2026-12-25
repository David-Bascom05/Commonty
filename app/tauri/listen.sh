# The library for words while speaking, where tauri.listen.json takes it from
# for the deb, the rpm and the AppImage: tauri/listen, its licences beside it.
#   bash app/tauri/listen.sh
set -euo pipefail
cd "$(dirname "$0")"
built=$(nix --extra-experimental-features 'nix-command flakes' build --no-link --print-out-paths ../..#checks.x86_64-linux.listen)
rm -rf listen
cp -rL --no-preserve=mode "$built" listen
