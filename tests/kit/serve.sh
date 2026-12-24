# The kit's gallery, to look at: http://127.0.0.1:8773/gallery.html
#   bash tests/kit/serve.sh [port]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
at=$(mktemp -d)
trap 'rm -rf "$at"' EXIT
cp -r "$here/../../app/web/." "$here"/gallery* "$at/"
echo "http://127.0.0.1:${1:-8773}/gallery.html"
python3 -m http.server "${1:-8773}" --bind 127.0.0.1 --directory "$at"
