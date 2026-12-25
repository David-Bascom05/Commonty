# offline.sh LIBRARY EXPORTS NEEDS: a library that hears people talk has no way to a network. It gives only our functions, needs
# only these of the system's libraries, calls nothing that opens a connection or runs another program, and holds no address to
# report to. (The phone's check, core/translate/native/offline.sh, says the same of its library.)
set -euo pipefail
library=$1
bad() { echo "$library: $1" >&2; exit 1; }
[ "$(nm -D --defined-only "$library" | cut -d' ' -f3 | sort | xargs)" = "$2" ] || bad "exports something else: $(nm -D --defined-only "$library" | cut -d' ' -f3 | sort | xargs)"
needs=$(readelf -d "$library" | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p' | sort)
for n in $needs; do case " $3 " in *" $n "*) ;; *) bad "needs $n" ;; esac; done
asks=$(nm -D --undefined-only "$library" | sed 's/.* U //; s/.* w //; s/@.*//')
words=$(strings "$library")
# grep says 1 for "nothing found"; anything else, a broken search too, fails
none() { local found status=0; found=$(grep "$1" "$2" <<<"$3") || status=$?; [ $status = 1 ] || bad "$4: $(head -c 600 <<<"$found")"; }
none -xE 'socket(pair)?|connect|bind|listen|accept4?|send(to|msg|mmsg)?|recv(from|msg|mmsg)?|getaddrinfo|gethostby.*|exec[vl].*|posix_spawn.*|system|popen|fork' "$asks" "can reach further than its own process"
none -iE '[a-z0-9]\.microsoft\.com|aria\.|1DS|HttpClient|ingestion|instrumentation *key' "$words" "holds an address or a sender of reports"
