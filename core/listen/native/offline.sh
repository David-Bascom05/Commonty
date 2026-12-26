# offline.sh LIBRARY EXPORTS NEEDS GLIBC: a library that hears people talk has no way to a network. It gives only our functions, needs
# only these of the system's libraries, calls nothing that opens a connection or runs another program, and holds no address to
# report to. And it loads outside Nix: no search path of its own, and no C library newer than GLIBC. (The phone's check, core/translate/native/offline.sh, says the same of its library.)
set -euo pipefail
library=$1
bad() { echo "$library: $1" >&2; exit 1; }
[ "$(nm -D --defined-only "$library" | cut -d' ' -f3 | sort | xargs)" = "$2" ] || bad "exports something else: $(nm -D --defined-only "$library" | cut -d' ' -f3 | sort | xargs)"
needs=$(readelf -d "$library" | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p' | sort)
for n in $needs; do case " $3 " in *" $n "*) ;; *) bad "needs $n" ;; esac; done
! readelf -d "$library" | grep -E 'R(UN)?PATH' || bad "looks for its libraries in a folder of its own"
newest=$(objdump -T "$library" | grep -oE 'GLIBC_[0-9]+\.[0-9.]+' | cut -d_ -f2 | sort -uV | tail -1)
[ "$(printf '%s\n' "$newest" "$4" | sort -V | tail -1)" = "$4" ] || bad "needs the C library $newest, newer than $4"
asks=$(nm -D --undefined-only "$library" | sed 's/.* U //; s/.* w //; s/@.*//')
words=$(strings "$library")
# grep says 1 for "nothing found"; anything else, a broken search too, fails
none() { local found status=0; found=$(grep "$1" "$2" <<<"$3") || status=$?; [ $status = 1 ] || bad "$4: $(head -c 600 <<<"$found")"; }
none -xE 'socket(pair)?|connect|bind|listen|accept4?|send(to|msg|mmsg)?|recv(from|msg|mmsg)?|getaddrinfo|gethostby.*|exec[vl].*|posix_spawn.*|system|popen|fork' "$asks" "can reach further than its own process"
none -iE '[a-z0-9]\.microsoft\.com|aria\.|1DS|HttpClient|ingestion|instrumentation *key' "$words" "holds an address or a sender of reports"
