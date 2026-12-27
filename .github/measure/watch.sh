R=repos/David-Bascom05/commonty/actions/runs/$1; last=
while :; do
  s=$(gh api $R --jq '.status+" "+(.conclusion//"")' 2>/dev/null)
  gh api "$R/jobs?per_page=100" > q/w.json 2>/dev/null || { sleep 60; continue; }
  bad=$(jq -r '.jobs[]|.name as $n|.id as $i|.steps[]?|select(.conclusion=="failure")|"RED \($i) \($n[0:50]): \(.name)"' q/w.json)
  now=$(jq -r '[.jobs[]|.status+"/"+(.conclusion//"")]|group_by(.)|map("\(.[0]) \(length)")|join(", ")' q/w.json)
  [ "$now" = "$last" ] || echo "$(date -u +%T) $now"; last=$now
  [ -n "$bad" ] && { echo "$bad"; exit 1; }
  case $s in completed*) echo "END $s"; exit 0;; esac
  sleep 60
done
