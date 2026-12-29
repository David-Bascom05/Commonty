# The site's own part, as an ordinary user: its disk is the standard input,
# which the server does not get. First how it is started, zeros up to 8 KB, then
# the archive, of which no more is taken than was packed: a disk is of whole
# blocks.
set -eo pipefail
head=$(dd bs=8192 count=1 status=none | tr -d '\0')
size=$(jq -er .size <<< "$head")
command=$(jq -er .start.command <<< "$head")
folder=$(jq -er .start.folder <<< "$head")
{ head -c "$size"; } | tar --extract --gzip --no-same-owner --no-same-permissions --directory /srv/site
cd -- "/srv/site/$folder"
exec sh -c "$command" < /dev/null
