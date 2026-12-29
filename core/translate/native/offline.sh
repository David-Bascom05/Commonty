# offline.sh TOOLS LIBRARY EXPORTS NEEDS: a library that hears people talk has
# no way to a network. It gives only our functions, needs only these of the
# phone's libraries, calls nothing that opens a connection or runs Java or
# another program, and holds no address to report to.
set -euo pipefail
tools=$1 library=$2
bad() { echo "$library: $1" >&2; exit 1; }
[ "$("$tools/llvm-nm" -D --defined-only "$library" | cut -d' ' -f3 | sort | xargs)" = "$3" ] || bad "exports something else"
needs=$("$tools/llvm-readelf" -d "$library" | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p' | sort)
for n in $needs; do case " $4 " in *" $n "*) ;; *) bad "needs $n" ;; esac; done
asks=$("$tools/llvm-nm" -D --undefined-only "$library" | sed 's/.* U //; s/.* w //; s/@.*//')
words=$("$tools/llvm-strings" "$library")
# grep says 1 for "nothing found"; anything else, a broken search too, fails
none() { local found status=0; found=$(grep "$1" "$2" <<<"$3") || status=$?; [ $status = 1 ] || bad "$4: $(head -c 600 <<<"$found")"; }
none -xE 'socket(pair)?|connect|bind|listen|accept4?|send(to|msg|mmsg)?|recv(from|msg|mmsg)?|getaddrinfo|gethostby.*|android_res_.*|android_getaddrinfo.*|syscall_socket|JNI_.*|exec[vl].*|posix_spawn.*|system|popen|fork' "$asks" "can reach further than its own process"
none -iE '[a-z0-9]\.microsoft\.com|aria\.|1DS|HttpClient|ingestion|instrumentation *key' "$words" "holds an address or a sender of reports"
