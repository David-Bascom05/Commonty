#!/usr/bin/env bash
# The merge queue's logic (.github/queue.py) against a stand-in GitHub
# (queue-github.py): a bare repository for the branches, a JSON file for pull
# requests, labels, runs, checks and the protected merge.
#   bash tests/ci/queue.sh [queue.py queue-github.py]
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
driver=${1:-$here/../../.github/queue.py}
github=${2:-$here/queue-github.py}
tmp=$(mktemp -d)
done_() {
  local rc=$?
  [ "$rc" = 0 ] || tail -20 "$tmp/driver.log" >&2
  rm -rf "$tmp"
  exit "$rc"
}
trap done_ EXIT

# the same on a laptop and in GitHub Actions: there queue.py asks the real
# GitHub about QUEUE_TOKEN, which refuses this test's
unset GITHUB_ACTIONS GITHUB_API_URL GITHUB_SERVER_URL QUEUE_TOKEN
export FAKE_ORIGIN=$tmp/origin.git FAKE_STATE=$tmp/state.json
export GITHUB_REPOSITORY=owner/repo QUEUE_DEPTH=4 QUEUE_GROUP=1 GH_TOKEN=test QUEUE_POLL_DISPATCH=0 PYTHONDONTWRITEBYTECODE=1
export GIT_CONFIG_GLOBAL=$tmp/gitconfig GIT_CONFIG_NOSYSTEM=1
git config --global user.name test
git config --global user.email test@invalid
git config --global init.defaultBranch main
mkdir "$tmp/bin"
printf '#!/bin/sh\nexec python3 %s "$@"\n' "$github" > "$tmp/bin/gh"
chmod +x "$tmp/bin/gh"
export PATH=$tmp/bin:$PATH
fake() { python3 "$github" "$@"; }

git init -q --bare "$FAKE_ORIGIN"
git clone -q "$FAKE_ORIGIN" "$tmp/work" 2>/dev/null
cd "$tmp/work"
echo base > README
git add README
git commit -qm base
git push -q origin main
git clone -q "$FAKE_ORIGIN" "$tmp/driver"
fake init owner/repo

pass=0
fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { pass=$((pass + 1)); echo "ok - $*"; }
# the gates each combination is judged by (GATES in queue.py)
g=$(python3 -c "import ast,sys; t=open(sys.argv[1]).read(); print(len(ast.literal_eval(t.split('GATES = ',1)[1].split('}',1)[0]+'}')))" "$driver")
# the cache builds main's run is asked for after a merge (CACHES in queue.py)
caches=$(python3 -c "import ast,sys; t=open(sys.argv[1]).read(); print(len(ast.literal_eval(t.split('CACHES = ',1)[1].split(')',1)[0]+')')))" "$driver")
[ "$g" = 6 ] || fail "expected 6 gates in queue.py, got $g"
q() { (cd "$tmp/driver" && python3 "$driver" once 2>>"$tmp/driver.log"); }
get() { fake get "$1"; }
ref() { git -C "$FAKE_ORIGIN" rev-parse -q --verify "$1" 2>/dev/null || true; }
tree() { git -C "$FAKE_ORIGIN" rev-parse "$1^{tree}"; }
# a pull request n on branch b adding file f
pr() {
  local n=$1 b=$2 f=$3 content=${4:-$3}
  git checkout -q -B "$b" origin/main
  mkdir -p "$(dirname "$f")"
  echo "$content" > "$f"
  git add "$f"
  git commit -qm "$b"
  git push -q -f origin "$b"
  fake open "$n" "$b" "${@:5}"
}
labels() { get prs | jq -r --arg n "$1" '.[$n].labels | join(",")'; }
state() { get prs | jq -r --arg n "$1" '.[$n].state'; }
comments() { get comments | jq -r --argjson n "$1" '[.[] | select(.pr == $n) | .body] | join("\n")'; }
# the pull requests merged into main, oldest first, from its first parents
merged() { git -C "$FAKE_ORIGIN" log --first-parent --reverse --format=%s main | sed -n 's/^Merge pull request #\([0-9]*\) .*/\1/p' | tr '\n' ' '; }
dispatches() { get log | jq -r '[.[] | select(startswith("dispatch"))] | length'; }
git fetch -q origin

# 1. Order is the order labels were added; the combinations are tested at
# once and merge in that order, each merge the tree tested
pr 1 one a.txt
pr 2 two b.txt
pr 3 three c.txt
base=$(ref main)
fake label 2 queue
fake label 1 queue
fake label 3 queue
q
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/2^1)" = "$base" ] || fail "queue/2 is not main+#2"
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/1^1)" = "$(ref queue/2)" ] || fail "queue/1 is not main+#2+#1"
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/3^1)" = "$(ref queue/1)" ] || fail "queue/3 is not main+#2+#1+#3"
[ "$(dispatches)" = $((3 * g)) ] || fail "expected the $g gates on each of 3 combinations, got $(dispatches)"
get runs | jq -e --arg b "$base" 'all(.[]; .inputs.base == $b)' >/dev/null || fail "a combination measured against another base"
ok "three combinations built in label order and dispatched together"
tested=$(for n in 2 1 3; do tree "queue/$n"; done)
q  # nothing finished: nothing merges, nothing is dispatched again
[ "$(merged)" = "" ] && [ "$(dispatches)" = $((3 * g)) ] || fail "merged or dispatched before the gates finished"
fake ci
q
[ "$(merged)" = "2 1 3 " ] || fail "merged in order '$(merged)', not 2 1 3"
landed=$(for i in 3 2 1; do tree "main~$((i - 1))"; done)
[ "$tested" = "$landed" ] || fail "main's merges are not the trees tested"
[ -z "$(git -C "$FAKE_ORIGIN" for-each-ref refs/heads/queue/)" ] || fail "queue branches left"
get checks | jq -e '[.[] | select(.name == "queue-tested" and .conclusion == "success")] | length == 3' >/dev/null || fail "queue-tested not on the heads"
get statuses | jq -e '[.[] | select(.context == "queue-tested" and .state == "success" and (.target_url | test("/actions/runs/")))] | length == 3' >/dev/null || fail "no queue-tested status, linking the run, on the heads"
get runs | jq -e --arg b "$base" --argjson g "$caches" '[.[] | select(.head_branch == "main" and .inputs.base == $b)] | length == $g' >/dev/null || fail "main's cache builds not dispatched once, against the old main"
get runs | jq -e '[.[] | select(.head_branch == "main") | .path | split("/") | last] - ["app.yml", "storage.yml", "proofs.yml"] | length == 0' >/dev/null || fail "a test workflow dispatched on main"
[ "$(labels 1)" = "" ] || fail "#1 keeps its label"
ok "merged 2, 1, 3 in order; each merge on main is the tree tested; main's cache builds asked for once, no test"

# 2. A failing pull request is taken out, and the ones behind it are tested
# again without it; nothing retried
pr 4 four fail-proofs
pr 5 five e.txt
pr 6 six f.txt
for n in 4 5 6; do fake label $n queue; done
q
fake ci
q
[ "$(labels 4)" = "queue-failed" ] || fail "#4 labels: $(labels 4)"
comments 4 | grep -q 'proofs.yml failure' || fail "#4's comment does not say what failed"
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/5^1)" = "$(ref main)" ] || fail "#5 not rebuilt on main without #4"
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/6^1)" = "$(ref queue/5)" ] || fail "#6 not rebuilt on #5"
git -C "$FAKE_ORIGIN" cat-file -e queue/6:fail-proofs 2>/dev/null && fail "#4 still in #6's combination"
fake ci
q
[ "$(state 4)" = open ] || fail "#4 merged"
[ "$(merged)" = "2 1 3 5 6 " ] || fail "after the failure: $(merged)"
ok "failing #4 out with its run linked; #5 and #6 tested again without it and merged"

# 3. A failure behind a combination still running waits: the one in front
# may be the cause
pr 7 seven g.txt
pr 8 eight fail-os
fake set hold '["g.txt"]'
fake label 7 queue
fake label 8 queue
q
fake ci
q
[ "$(labels 8)" = queue ] || fail "#8 taken out while #7 still ran"
fake set hold '[]'
fake ci
q
[ "$(labels 8)" = queue-failed ] && [ "$(state 7)" = merged ] || fail "#7 $(state 7), #8 $(labels 8)"
ok "a failure is blamed only once everything before it passed"

# 4. A queued pull request is finished: a push to it takes it out, its runs
# stopped, the ones behind built again without it; only a person queues it
# again, and nothing of the new head was tested or merged
pr 9 nine h.txt
pr 10 ten i.txt
pr 11 eleven j.txt
fake set hold '["h.txt"]'
for n in 9 10 11; do fake label $n queue; done
q
old10=$(ref queue/10)
old11=$(ref queue/11)
h10=$(ref ten)
git checkout -q ten
echo more > i2.txt
git add i2.txt
git commit -qm more
git push -q origin ten
fake sync 10
q
[ "$(labels 10)" = queue-failed ] || fail "#10 still queued after a push: $(labels 10)"
comments 10 | grep -q "head moved from ${h10:0:12} to $(ref ten | cut -c1-12)" || fail "#10 not told which heads"
comments 10 | grep -q 'while it was queued, so it was not finished' || fail "#10's comment does not say why"
[ -z "$(ref queue/10)" ] || fail "#10's queue branch kept"
get runs | jq -e --arg s "$old10" --argjson g "$g" '[.[] | select(.head_sha == $s and .conclusion == "cancelled")] | length == $g' >/dev/null || fail "#10's runs not stopped"
get runs | jq -e --arg s "$old11" --argjson g "$g" '[.[] | select(.head_sha == $s and .conclusion == "cancelled")] | length == $g' >/dev/null || fail "old #11 runs not cancelled"
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/11^1)" = "$(ref queue/9)" ] || fail "#11 not rebuilt on #9 alone"
fake set hold '[]'
fake ci
q
[ "$(merged)" = "2 1 3 5 6 7 9 11 " ] || fail "after the push: $(merged)"
[ "$(state 10)" = open ] || fail "#10 merged after a push while queued"
fake label 10 queue
q
fake ci
q
[ "$(state 10)" = merged ] || fail "#10 not merged once queued again by hand: $(state 10) $(labels 10)"
git -C "$FAKE_ORIGIN" cat-file -e main:i2.txt || fail "#10's new head not merged"
ok "#10 pushed to while queued: taken out, its runs stopped, #11 tested without it; queued again by hand, merged"

# 4b. A push between the label and the driver's first pass: the head GitHub
# had when the label was added is the one that counts, so the new head is
# never tested; the pull request is taken out
pr 20 twenty u20.txt
fake label 20 queue
git checkout -q twenty
echo late > u20b.txt
git add u20b.txt
git commit -qm late
git push -q origin twenty
fake sync 20
d=$(dispatches)
q
[ "$(labels 20)" = queue-failed ] || fail "#20 tested with a head pushed after its label: $(labels 20)"
comments 20 | grep -q 'while it was queued, so it was not finished' || fail "#20 not told"
[ -z "$(ref queue/20)" ] && [ "$(dispatches)" = "$d" ] || fail "#20's new head was built or dispatched"
ok "a push after the label and before the first pass: taken out, the new head never tested"

# 5. The tree guard: what merges must be the tree tested. A queue branch
# whose tree is not the merge it claims (pushed by hand) is tested, but never
# merged: built again from the pull request and tested again
pr 12 twelve k.txt
fake label 12 queue
q
q12=$(ref queue/12)
blob=$(echo surprise | git -C "$FAKE_ORIGIN" hash-object -w --stdin)
t=$( (git -C "$FAKE_ORIGIN" ls-tree "$q12"; printf '100644 blob %s\tsurprise\n' "$blob") | git -C "$FAKE_ORIGIN" mktree)
forged=$(git -C "$FAKE_ORIGIN" log -1 --format=%B "$q12" | git -C "$FAKE_ORIGIN" commit-tree "$t" -p "$q12^1" -p "$q12^2")
git -C "$FAKE_ORIGIN" update-ref refs/heads/queue/12 "$forged"
q  # the forged commit is tested: its runs are asked for
fake ci
q  # passed, but it is not the merge of #12: not merged, built again
[ "$(state 12)" = open ] || fail "the hand-pushed tree was merged"
q
fake ci
q
[ "$(state 12)" = merged ] || fail "#12 not merged after its branch was built again"
git -C "$FAKE_ORIGIN" cat-file -e main:surprise 2>/dev/null && fail "the hand-pushed tree reached main"
get checks | jq -e --arg h "$(ref twelve)" '[.[] | select(.name == "queue-tested" and .head_sha == $h)] | length == 1' >/dev/null || fail "#12 got more than one queue-tested"
ok "a queue branch whose tree is not its merge is built again, never merged"

pr 13 thirteen l.txt
fake set tamper_final '[13]'
fake label 13 queue
q
fake ci
if q; then fail "the driver carried on after main became an untested tree"; fi
comments 13 | grep -q 'has stopped' || fail "#13 not told the queue stopped"
[ -n "$(ref queue/stop)" ] || fail "no queue/stop"
if q; then fail "a later driver ran past queue/stop"; fi
git push -q origin :queue/stop
fake set tamper_final '[]'
git -C "$FAKE_ORIGIN" update-ref refs/heads/main "$(ref main^1)"
fake set prs "$(get prs | jq '.["13"].state = "closed"')"
ok "a merge that lands a different tree stops the queue loudly"

# 6. Who may queue: the owner's own branches only; and protection holds
pr 14 fourteen m.txt m owner other/repo
pr 15 fifteen n.txt n mallory
for n in 14 15; do fake label $n queue; done
q
comments 14 | grep -q 'fork' || fail "a fork's pull request not refused"
comments 15 | grep -q 'opened by mallory' || fail "a stranger's pull request not refused"
[ "$(labels 14)$(labels 15)" = queue-failedqueue-failed ] || fail "fork or stranger still queued"
[ -z "$(ref queue/14)$(ref queue/15)" ] || fail "a fork's or stranger's head was pushed to a queue branch"
# without the queue's check, the protected merge refuses
pr 16 sixteen o.txt
if gh api -X PUT repos/owner/repo/pulls/16/merge --input - <<<"{\"merge_method\":\"merge\",\"sha\":\"$(ref sixteen)\"}" >/dev/null 2>&1; then
  fail "merged without queue-tested"
fi
ok "forks and other authors refused; protection refuses a merge without queue-tested"

# 7. A conflict is taken out; a workflow change needs QUEUE_TOKEN
pr 17 seventeen same.txt one
pr 18 eighteen same.txt two
pr 19 nineteen .github/workflows/x.yml x
for n in 17 18 19; do fake label $n queue; done
q
comments 18 | grep -q 'does not merge cleanly' || fail "#18's conflict"
comments 19 | grep -q 'QUEUE_TOKEN' || fail "#19's workflow change without a token"
[ -n "$(ref queue/17)" ] || fail "#17 not queued"
fake label 19 queue
# from here on the queue has a token that may push workflow changes
export QUEUE_TOKEN=writer
q
[ -n "$(ref queue/19)" ] || fail "#19 not queued with a token"
ok "a conflict and a token-less workflow change are refused; with a token it queues"

# 8. Main moved outside the queue (an admin's merge): everything is built
# again on it
fake set hold '["same.txt"]'
fake ci
n_before=$(dispatches)
git checkout -q -B admin origin/main
git pull -q origin main
echo admin > admin.txt
git add admin.txt
git commit -qm admin
git push -q origin admin:main
q
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/17^1)" = "$(ref main)" ] || fail "#17 not rebuilt on the new main"
[ "$(dispatches)" -gt "$n_before" ] || fail "nothing dispatched again"
fake set hold '[]'
fake ci
main_runs() { get runs | jq '[.[] | select(.head_branch == "main")] | length'; }
m_runs=$(main_runs)
q
[ "$(state 17)" = merged ] && [ "$(state 19)" = merged ] || fail "#17 $(state 17), #19 $(state 19)"
# merged with QUEUE_TOKEN, a real push: main's push runs start by themselves,
# so the queue asks for none (the VM tests would run twice)
[ "$(main_runs)" = "$m_runs" ] || fail "main's runs dispatched after a merge with a token: $m_runs then $(main_runs)"
ok "main moved by someone else: combinations rebuilt on it, then merged; with a token no main runs asked for"

# 9. A relabel after a fix takes the pull request back, queue-failed goes
git checkout -q four
git rm -q fail-proofs
git commit -qm fix
git push -q origin four
fake sync 4
fake label 4 queue
q
[ "$(labels 4)" = queue ] || fail "#4 labels after requeue: $(labels 4)"
fake ci
q
[ "$(state 4)" = merged ] || fail "#4 not merged after its fix"
ok "fixed and queued again: queue-failed removed, merged"

# 10. Only the queue's own runs count: a run dispatched by hand on a queue
# branch, with another base, passes nothing
pr 30 thirty fail-app
fake set hold '["fail-app"]'
fake label 30 queue
q
fake set actor '"David"'
gh api -X POST repos/owner/repo/actions/workflows/app.yml/dispatches --input - <<<'{"ref":"queue/30","inputs":{"base":"0000"}}' >/dev/null
fake set actor '"github-actions[bot]"'
fake set force "[$(get runs | jq 'map(.id) | max')]"
fake set hold '[]'
fake ci
q
[ "$(state 30)" = open ] || fail "a run dispatched by hand passed #30"
fake ci
q
[ "$(labels 30)" = queue-failed ] || fail "#30 not taken out by the queue's own run: $(labels 30)"
ok "a hand-dispatched run on a queue branch counts for nothing; the queue's own run decides"

# 12. A dispatch GitHub answers without the run's id: the queue stops
# rather than guess which run on the branch is its own
pr 32 thirtytwo r.txt
fake set no_run_details true
fake label 32 queue
if q; then fail "the queue judged #32 by a run it could not name"; fi
grep -q 'named no run' "$tmp/driver.log" || fail "no word of the missing run id"
fake set no_run_details false
fake ci
q
fake ci
q
[ "$(state 32)" = merged ] || fail "#32 not merged once dispatches name their runs: $(state 32)"
ok "a dispatch without a run id stops the queue; it never adopts a run found on the branch"

# 13. A forged queue-runs check, naming a run another workflow dispatched
# with the wrong base, passes nothing: every run is checked with GitHub
pr 33 thirtythree fail-os
fake set hold '["fail-os"]'
fake label 33 queue
q
gh api -X POST repos/owner/repo/actions/workflows/os.yml/dispatches --input - <<<'{"ref":"queue/33","inputs":{"base":"0000"},"return_run_details":true}' >/dev/null
forged=$(get runs | jq 'map(.id) | max')
fake set force "[$forged]"
q33=$(ref queue/33)
runs=$(get runs | jq -c --arg s "$q33" '[.[] | select(.head_sha == $s and .conclusion != "cancelled")] | group_by(.path) | map({key: (.[0].path | split("/") | last), value: max_by(.id).id}) | from_entries')
gh api -X POST repos/owner/repo/check-runs --input - >/dev/null <<EOF2
{"name":"queue-runs","head_sha":"$q33","status":"completed","conclusion":"neutral",
 "output":{"title":"forged","summary":$(jq -n --arg b "$(git -C "$FAKE_ORIGIN" log -1 --format=%B "$q33" | sed -n 's/^Queue-Base: //p')" --argjson r "$runs" '{base: $b, runs: $r} | tostring')}}
EOF2
fake set hold '[]'
fake ci
q
[ "$(state 33)" = open ] || fail "a forged queue-runs record passed #33"
fake ci
q
[ "$(labels 33)" = queue-failed ] || fail "#33 not taken out by the queue's own run: $(labels 33)"
ok "a forged queue-runs record naming someone else's run passes nothing"

# 12. Main's protection reads the status: a check run GitHub files where it
# is not seen (a superseded run's suite, #392) does not hold a merge up. If
# GitHub counts neither, the pull request is taken out once, with what to do,
# never retried every pass
fake set hold '[]'
fake set checks_unseen true
pr 40 forty s40.txt
fake label 40 queue
q
fake ci
q
[ "$(state 40)" = merged ] || fail "#40 not merged on the status alone: $(state 40) $(labels 40)"
ok "a check run GitHub does not see: the merge goes through on the status"
fake set statuses_unseen true
pr 41 fortyone s41.txt
fake label 41 queue
q
fake ci
q
[ "$(state 41)" = open ] && [ "$(labels 41)" = queue-failed ] || fail "#41: $(state 41) $(labels 41)"
comments 41 | grep -q 'Merge it by hand' || fail "#41's comment does not say what to do"
q
q
h41=$(get prs | jq -r '."41".head_sha')
n41=$(get statuses | jq --arg h "$h41" '[.[] | select(.sha == $h)] | length')
[ "$n41" = 2 ] || fail "#41 tried again: $n41 statuses on its head"
get statuses | jq -e --arg h "$h41" '[.[] | select(.sha == $h)] | last | .state == "failure"' >/dev/null || fail "#41's status left green"
fake set checks_unseen false
fake set statuses_unseen false
ok "GitHub counting nothing: taken out once with what to do, the status turned red"

# The storage and VM tests gate the queue as the others do (David,
# 2026-12-22): main's protection names queue-tested only, so a combination
# whose storage-required or vm-required failed is never merged
m_before=$(merged)
pr 51 fiftyone fail-storage
pr 52 fiftytwo fail-vm
for n in 51 52; do fake label $n queue; done
for _ in 1 2 3 4 5 6; do q; fake ci; done
q
[ "$(state 51)" = open ] && [ "$(labels 51)" = queue-failed ] || fail "#51: $(state 51) $(labels 51)"
comments 51 | grep -q 'storage.yml failure' || fail "#51's comment does not say storage failed"
[ "$(state 52)" = open ] && [ "$(labels 52)" = queue-failed ] || fail "#52: $(state 52) $(labels 52)"
comments 52 | grep -q 'vm.yml failure' || fail "#52's comment does not say the VM tests failed"
[ "$(merged)" = "$m_before" ] || fail "merged past a failed storage or VM gate: $(merged)"
ok "a failed storage-required or vm-required keeps a pull request out of main"

# 14. Labelling another pull request appends a combination behind the ones
# being tested: they keep their branches and their runs, nothing is
# cancelled or built again, and only the new combination is dispatched
fake set hold '["t60.txt"]'
pr 60 sixty t60.txt
pr 61 sixtyone t61.txt
fake label 60 queue
fake label 61 queue
q
fake ci
q60=$(ref queue/60)
q61=$(ref queue/61)
d=$(dispatches)
cancelled() { get runs | jq '[.[] | select(.conclusion == "cancelled")] | length'; }
c=$(cancelled)
going() { get runs | jq --arg s "$1" '[.[] | select(.head_sha == $s and .status == "in_progress")] | length'; }
[ "$(going "$q60")" = 6 ] && [ "$(going "$q61")" = 6 ] || fail "the combinations are not running"
pr 62 sixtytwo t62.txt
fake label 62 queue
q
[ "$(ref queue/60)" = "$q60" ] && [ "$(ref queue/61)" = "$q61" ] || fail "labelling #62 rebuilt a combination being tested"
[ "$(cancelled)" = "$c" ] || fail "labelling #62 cancelled $(( $(cancelled) - c )) runs"
[ "$(going "$q60")" = 6 ] && [ "$(going "$q61")" = 6 ] || fail "the running combinations lost runs"
[ "$(dispatches)" = $((d + 6)) ] || fail "labelling #62 dispatched $(( $(dispatches) - d )), not its own 6"
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/62^1)" = "$q61" ] || fail "#62 not built behind #61"
ok "labelling a new pull request leaves the running combinations alone and dispatches only its own"

# 15. No double dispatch: further passes ask for nothing while the runs go,
# and a driver that lost the record of the runs (its queue-runs check gone)
# does not dispatch over the ones still running; it asks again only once
# they are over, since a run it cannot name is never adopted
d=$(dispatches)
q
q
[ "$(dispatches)" = "$d" ] || fail "passes while the runs go dispatched $(( $(dispatches) - d )) more"
fake set checks "$(get checks | jq --arg s "$q60" 'map(if .head_sha == $s and .name == "queue-runs" then .name = "lost" else . end)')"
q
[ "$(dispatches)" = "$d" ] || fail "a driver without the record dispatched over running runs"
[ "$(going "$q60")" = 6 ] || fail "the runs on #60 were cancelled"
grep -q 'already queued or running; not dispatched again' "$tmp/driver.log" || fail "no word of the runs still going"
fake set hold '[]'
fake ci
q
[ "$(dispatches)" = $((d + 6)) ] || fail "the unnamed finished runs were not asked for again: $(( $(dispatches) - d ))"
[ "$(state 60)" = open ] || fail "#60 merged on runs the driver cannot name"
fake ci
q
[ "$(state 60)$(state 61)$(state 62)" = mergedmergedmerged ] || fail "#60 $(state 60) #61 $(state 61) #62 $(state 62)"
ok "no dispatch twice for one workflow and commit while a run of it is queued or running"

# 16. One pull request gets runs (David, 2026-12-22): with the default depth,
# three labelled, only the first is built and dispatched; the second starts
# once the first merged
(
  export -n QUEUE_DEPTH
  unset QUEUE_DEPTH
  pr 70 seventy t70.txt
  pr 71 seventyone t71.txt
  pr 72 seventytwo t72.txt
  for n in 70 71 72; do fake label $n queue; done
  d=$(dispatches)
  q
  [ -n "$(ref queue/70)" ] && [ -z "$(ref queue/71)$(ref queue/72)" ] || fail "more than the front pull request built"
  [ "$(dispatches)" = $((d + g)) ] || fail "dispatched $(( $(dispatches) - d )), not the front's $g"
  get runs | jq -e --arg s "$(ref queue/70)" '[.[] | select(.status != "completed")] | all(.head_sha == $s)' >/dev/null || fail "a run for anything but the front"
  fake ci
  q
  [ "$(state 70)" = merged ] || fail "#70 not merged: $(state 70)"
  q  # the driver's next pass
  [ -n "$(ref queue/71)" ] && [ -z "$(ref queue/72)" ] || fail "#71 not next alone"
  [ "$(git -C "$FAKE_ORIGIN" rev-parse queue/71^1)" = "$(ref main)" ] || fail "#71 not built on the new main"
  for _ in 1 2 3 4; do fake ci; q; done
  [ "$(state 71)$(state 72)" = mergedmerged ] || fail "#71 $(state 71) #72 $(state 72)"
)
ok "with the default depth only the front pull request is built and tested; the next after it merged"

# 17. A job GitHub never gave a machine (cancelled with no runner and no step
# run, as "not acquired by Runner ... capacity constraints") is no result:
# that run's failed jobs are asked for again, the same run, its other
# workflows' runs kept; once it passes the pull request merges
export QUEUE_NO_MACHINE_WAIT=0 QUEUE_NO_MACHINE_TRIES=3
reruns() { get log | jq -r '[.[] | select(startswith("rerun"))] | length'; }
pr 80 eighty t80.txt
fake set no_machine '{"app.yml": 1}'
fake label 80 queue
q
d=$(dispatches)
r0=$(reruns)
fake ci
q
[ "$(labels 80)" = queue ] || fail "#80 taken out for a job GitHub gave no machine: $(labels 80)"
[ "$(reruns)" = $((r0 + 1)) ] || fail "the app run's failed jobs not asked for again: $(( $(reruns) - r0 ))"
[ "$(dispatches)" = "$d" ] || fail "a workflow dispatched again instead of the run's failed jobs"
grep -q 'GitHub gave no machine to platforms (macos-latest); its failed jobs asked for again (attempt 2 of at most 3)' "$tmp/driver.log" || fail "the retry not logged"
fake ci
q
[ "$(state 80)" = merged ] || fail "#80 not merged after its run's second attempt passed: $(state 80) $(labels 80)"
ok "a job GitHub gave no machine: the same run's failed jobs asked for again, then merged"

# 18. No machine attempt after attempt: after QUEUE_NO_MACHINE_TRIES the pull
# request goes out, saying GitHub had no machine, not that it failed
pr 81 eightyone t81.txt
fake set no_machine '{"os.yml": 9}'
fake label 81 queue
q
for _ in 1 2 3 4; do fake ci; q; done
[ "$(labels 81)" = queue-failed ] && [ "$(state 81)" = open ] || fail "#81: $(state 81) $(labels 81)"
comments 81 | grep -q 'GitHub had no machine for some of its jobs' || fail "#81's comment does not say GitHub had no machine"
comments 81 | grep -q 'not a failure of this pull request' || fail "#81 told it failed"
comments 81 | grep -q 'in 3 attempts' || fail "#81's comment does not say how many attempts"
fake set no_machine '{}'
ok "no machine three attempts running: taken out, told it was GitHub's capacity"

# 19. A job that got a machine and was cancelled or failed is a result, even
# beside one GitHub gave no machine: never asked for again
pr 82 eightytwo t82.txt
fake set no_machine '{"proofs.yml": 1}'
fake set cut_short '["proofs.yml"]'
fake label 82 queue
q
r0=$(reruns)
fake ci
q
[ "$(reruns)" = "$r0" ] || fail "a run with a job cut short asked for again"
[ "$(labels 82)" = queue-failed ] || fail "#82 not taken out for a job that ran and was cancelled: $(labels 82)"
comments 82 | grep -q 'proofs.yml failure' || fail "#82's comment does not name the failure"
fake set cut_short '[]'
fake set no_machine '{}'
ok "a job that ran and was cut short fails the pull request, never retried"

# 20. The attempt that counts is the queue's own: a run someone else asked
# for again counts for nothing, and the gate read is the newest attempt's
pr 83 eightythree t83.txt
fake set no_machine '{"deps.yml": 1}'
fake label 83 queue
q
fake ci
deps_run=$(get runs | jq --arg s "$(ref queue/83)" '[.[] | select(.head_sha == $s and (.path | endswith("deps.yml")))] | max_by(.id) | .id')
fake set token_actor '"David"'
gh api -X POST "repos/owner/repo/actions/runs/$deps_run/rerun-failed-jobs" >/dev/null
fake set token_actor '"github-actions[bot]"'
fake ci
d=$(dispatches)
q
[ "$(state 83)" = open ] || fail "#83 merged on an attempt someone else asked for"
[ "$(dispatches)" -gt "$d" ] || fail "deps.yml not asked for again after a rerun by someone else"
fake ci
q
[ "$(state 83)" = merged ] || fail "#83 not merged on the queue's own run: $(state 83) $(labels 83)"
ok "a rerun by someone else counts for nothing; the queue's own attempt decides"

# 21. A failure decides, whatever the queue-runs record says: a second run of
# the same gates on the same combination, started by the Actions token as a
# pull request's own workflow can, and named in a rewritten record, does not
# pass what failed
for how in another-run retried-job; do
  n=$([ "$how" = another-run ] && echo 90 || echo 91)
  pr "$n" "n$n" "v$n.txt"
  fake set hold "[\"v$n.txt\"]"
  fake label "$n" queue
  q
  qn=$(ref "queue/$n")
  mine=$(get runs | jq --arg s "$qn" '[.[] | select(.head_sha == $s and (.path | endswith("os.yml")))] | max_by(.id) | .id')
  if [ "$how" = another-run ]; then
    fake conclude "$mine" failure
    again=$(fake run os.yml "queue/$n" workflow_dispatch github-actions[bot] success "$qn")
    fake copy-title "$mine" "$again"
    fake rehint "$qn" os.yml "$again"
  else
    fake conclude "$mine" failure
    gh api -X POST "repos/owner/repo/actions/runs/$mine/rerun-failed-jobs" >/dev/null
  fi
  fake set hold '[]'
  fake ci
  q
  [ "$(state "$n")" = open ] && [ "$(labels "$n")" = queue-failed ] || fail "#$n merged on a $how: $(state "$n") $(labels "$n")"
done
ok "a failed gate run is never hidden by a later pass, by another run or by its own jobs run again"

# 22. By default a job GitHub gave no machine is asked for again on the very
# next pass, no gap, and the pull request goes out only after six attempts
unset QUEUE_NO_MACHINE_WAIT QUEUE_NO_MACHINE_TRIES
pr 84 eightyfour t84.txt
fake set no_machine '{"deps.yml": 9}'
fake label 84 queue
q
r0=$(reruns)
fake ci
q
[ "$(reruns)" = $((r0 + 1)) ] || fail "the failed jobs not asked for again on the next pass: $(( $(reruns) - r0 ))"
for _ in 1 2 3 4; do fake ci; q; done
[ "$(labels 84)" = queue ] || fail "#84 taken out before its sixth attempt: $(labels 84)"
fake ci
q
[ "$(labels 84)" = queue-failed ] || fail "#84 not taken out after six attempts: $(labels 84)"
comments 84 | grep -q 'in 6 attempts' || fail "#84's comment does not say six attempts"
comments 84 | grep -q "GitHub's capacity" || fail "#84's comment does not say it was GitHub's capacity"
fake set no_machine '{}'
ok "no machine: asked for again at once, out after six attempts, told it was GitHub's capacity"

# 22. A job that got a machine and failed decides at once, while its own
# run and five others go on: every run of the combination is stopped, the
# comment names the job, its step and its link and says what was stopped,
# and the next pull request starts only once the stopped runs are over
running='[{"name": "linux", "conclusion": "success", "step": "Tests"}, {"name": "walk", "conclusion": null}]'
midway() {
  local app=$1
  fake set midway "$(jq -n --argjson app "$app" --argjson r "$running" \
    '{"app.yml": $app, "os.yml": $r, "proofs.yml": $r, "deps.yml": $r, "storage.yml": $r, "vm.yml": $r}')"
}
running_of() { get runs | jq --arg s "$1" '[.[] | select(.head_sha == $s and .status != "completed")] | length'; }
stopped_of() { get runs | jq --arg s "$1" '[.[] | select(.head_sha == $s and .conclusion == "cancelled")] | length'; }
pr 90 ninety u90.txt
pr 91 ninetyone u91.txt
fake label 90 queue
fake label 91 queue
q
q90=$(ref queue/90)
q91=$(ref queue/91)
midway '[{"name": "linux", "conclusion": "failure", "step": "Tests"}, {"name": "walk", "conclusion": null}, {"name": "android", "conclusion": null}]'
fake set slow_cancel true
fake ci
[ "$(running_of "$q90")" = 6 ] || fail "#90's six runs not all going: $(running_of "$q90")"
q
[ "$(labels 90)" = queue-failed ] || fail "#90 not taken out on a failed job in a run still going: $(labels 90)"
comments 90 | grep -q 'linux in app.yml failure at step "Tests": https://github.com/owner/repo/actions/runs/[0-9]*/job/' || fail "#90's comment does not name the job, its step and its link: $(comments 90)"
comments 90 | grep -q 'Stopped by the queue at once, not failed: ' || fail "#90's comment does not say what was stopped"
comments 90 | grep -q 'vm.yml (' || fail "#90's comment does not name every stopped run"
[ "$(ref queue/91)" = "$q91" ] || fail "#91 built again while #90's stopped runs were still going"
fake set midway '{}'
fake set slow_cancel false
fake ci
[ "$(stopped_of "$q90")" = 6 ] || fail "#90's runs not all stopped: $(stopped_of "$q90")"
q
[ "$(git -C "$FAKE_ORIGIN" rev-parse queue/91^1)" = "$(ref main)" ] || fail "#91 not built again on main once #90's runs were over"
fake ci
q
[ "$(state 91)" = merged ] || fail "#91 not merged after #90 went: $(state 91) $(labels 91)"
ok "a failed job decides at once: every run stopped, the job, step and link said, the next waits for the machines"

# 23. A job of a matrix, two failures at once, a job GitHub gave no machine
# beside a real failure, and a failure in the very last job
case_of() {
  local n=$1 jobs=$2
  pr "$n" "c$n" "u$n.txt"
  fake label "$n" queue
  q
  midway "$jobs"
  fake ci
  q
  [ "$(labels "$n")" = queue-failed ] || fail "#$n not taken out: $(labels "$n")"
  fake set midway '{}'
  fake ci
  q
}
case_of 92 '[{"name": "platforms (macos-latest)", "conclusion": "failure", "step": "Tests"}, {"name": "platforms (windows-latest)", "conclusion": null}, {"name": "platforms (macos-15-intel)", "conclusion": null, "machine": false}]'
comments 92 | grep -q 'platforms (macos-latest) in app.yml failure at step "Tests"' || fail "#92: the matrix job not named"
comments 92 | grep -q 'platforms (windows-latest)' || fail "#92: the stopped matrix jobs not said"
case_of 93 '[{"name": "linux", "conclusion": "failure", "step": "Tests"}, {"name": "android", "conclusion": "timed_out", "step": "Build"}, {"name": "walk", "conclusion": null}]'
comments 93 | grep -q 'also failed by then: android in app.yml' || fail "#93: the second failure not listed"
case_of 94 '[{"name": "platforms (macos-latest)", "conclusion": "cancelled", "machine": false}, {"name": "linux", "conclusion": "failure", "step": "Tests"}, {"name": "walk", "conclusion": null}]'
comments 94 | grep -q 'linux in app.yml failure' || fail "#94: the real failure beside a no-machine job not named"
comments 94 | grep -q 'platforms (macos-latest) in' && fail "#94: a job given no machine named as a failure"
case_of 95 '[{"name": "linux", "conclusion": "success"}, {"name": "walk", "conclusion": "success"}, {"name": "android", "conclusion": "success"}, {"name": "bundle", "conclusion": "failure", "step": "Build"}]'
comments 95 | grep -q 'bundle in app.yml failure at step "Build"' || fail "#95: the last job's failure not named"
ok "a matrix job, two failures at once, no machine beside a failure, the last job: each decides at once"

# 24. A job GitHub gave no machine in a run still going is no failure: the
# run goes on, and its retry comes once it is over
pr 96 ninetysix u96.txt
fake label 96 queue
q
midway '[{"name": "platforms (macos-latest)", "conclusion": "cancelled", "machine": false}, {"name": "walk", "conclusion": null}]'
fake ci
q
[ "$(labels 96)" = queue ] || fail "#96 taken out for a job GitHub gave no machine: $(labels 96)"
fake set midway '{}'
fake ci
q
[ "$(state 96)" = merged ] || fail "#96 not merged: $(state 96) $(labels 96)"
ok "no machine in a run still going: no failure, nothing stopped"

# 26. The run cancelled itself once a job failed before
# the driver looked: the failed job is still a failure
app_run() { get runs | jq --arg s "$1" '[.[] | select(.head_sha == $s and (.path | endswith("app.yml")))] | last | .id'; }
cancel() { fake api -X POST "repos/owner/repo/actions/runs/$1/cancel" >/dev/null; }
pr 99 ninetynine u99.txt
fake label 99 queue
q
midway_app() { fake set midway "$(jq -n --argjson j "$1" '{"app.yml": $j}')"; }
midway_app '[{"name": "linux", "conclusion": "failure", "step": "Tests"}, {"name": "walk", "conclusion": null}]'
fake ci
cancel "$(app_run "$(ref queue/99)")"
fake set midway '{}'
q
[ "$(labels 99)" = queue-failed ] || fail "#99 not taken out for a failed job in a cancelled run: $(labels 99)"
comments 99 | grep -q 'linux in app.yml failure at step "Tests"' || fail "#99's comment does not name the job: $(comments 99)"
ok "a failed job in a run already cancelled is a failure"

# 27. A cancelled run with no failed job is no result: asked for again
pr 100 hundred u100.txt
fake label 100 queue
q
midway_app '[{"name": "linux", "conclusion": "success"}, {"name": "walk", "conclusion": null}]'
fake ci
cancel "$(app_run "$(ref queue/100)")"
fake set midway '{}'
d=$(dispatches)
q
[ "$(labels 100)" = queue ] || fail "#100 taken out for a cancelled run with no failed job: $(labels 100) $(comments 100)"
[ "$(dispatches)" = $((d + 1)) ] || fail "the cancelled run not asked for again: $(( $(dispatches) - d ))"
fake ci
q
[ "$(state 100)" = merged ] || fail "#100 not merged: $(state 100) $(labels 100)"
ok "a cancelled run with no failed job is asked for again"

# Groups (QUEUE_GROUP, default 4): one test run of main with several finished
# pull requests on it
export QUEUE_GROUP=4 QUEUE_DEPTH=1
git -C "$tmp/work" fetch -q origin
files() { git -C "$FAKE_ORIGIN" ls-tree -r --name-only main; }
has() { files | grep -qx "$1"; }
runs_of() { echo $((($(dispatches) - $1) / g)); }  # combinations tested since
queued() { get prs | jq '[.[] | select(.state == "open" and (.labels | index("queue")))] | length'; }
drive() { for _ in $(seq 20); do q; [ "$(queued)" = 0 ] && return 0; fake ci; done; fail "the queue never emptied"; }
branches() { git -C "$FAKE_ORIGIN" for-each-ref --format='%(refname:lstrip=3)' refs/heads/queue/ | tr '\n' ' '; }
# four pull requests n..n+3, adding the files given, labelled in order
four() {
  local n=$1 i=0 f
  shift
  for f in "$@"; do pr $((n + i)) "g$((n + i))" "$f"; i=$((i + 1)); done
  for i in 0 1 2 3; do fake label $((n + i)) queue; done
}
pos() { merged | tr ' ' '\n' | grep -nx "$1" | cut -d: -f1; }

# 28. A group that passes: one run, of the last commit alone; merged in order,
# each merge the tree the queue built, main ending on the tree tested; main's
# runs asked for once; one comment each saying which group and where
four 100 a100 a101 a102 a103
d=$(dispatches)
before=$(ref main)
q
[ "$(branches)" = "103 " ] || fail "not one branch for the group: $(branches)"
[ "$(runs_of "$d")" = 1 ] || fail "not one run for four pull requests"
built=$(for i in 3 2 1 0; do git -C "$FAKE_ORIGIN" rev-parse "queue/103~$i^{tree}"; done)
top=$(ref queue/103)
m_runs=$(main_runs)
fake ci
q
[ "$(merged | awk '{print $(NF-3), $(NF-2), $(NF-1), $NF}')" = "100 101 102 103" ] || fail "merged: $(merged)"
landed=$(for i in 3 2 1 0; do tree "main~$i"; done)
[ "$built" = "$landed" ] || fail "a merge is not the tree the queue built"
[ "$(tree main)" = "$(tree "$top")" ] || fail "main did not end on the tree tested"
[ "$(ref main~4)" = "$before" ] || fail "something else landed"
[ "$(($(main_runs) - m_runs))" = 0 ] || fail "main's runs dispatched with a token"
for n in 100 101 102 103; do
  [ "$(comments $n | grep -c 'in one group with')" = 1 ] || fail "#$n not told once which group tested it"
  comments $n | grep -q "queue/103 ($top): https" || fail "#$n not told where"
done
get statuses | jq -e --arg h "$(ref g100)" '[.[] | select(.sha == $h and .state == "success")] | length == 1' >/dev/null || fail "#100 has no queue-tested"
get checks | jq -e --arg h "$(ref g100)" '[.[] | select(.head_sha == $h and .name == "queue-tested") | .output.summary] | .[0] | test("step 1 of 4")' >/dev/null || fail "#100's check claims its own tree ran"
[ -z "$(branches)" ] || fail "branches left: $(branches)"
ok "a group of four: one run, four merges of the trees built, main on the tree tested"

# 29. The bad one first: found in 3 runs, only it taken out, the three behind
# tested as one group
four 110 fail-app a111 a112 a113
d=$(dispatches)
drive
[ "$(labels 110)" = queue-failed ] && [ "$(state 110)" = open ] || fail "#110: $(state 110) $(labels 110)"
[ "$(state 111)$(state 112)$(state 113)" = mergedmergedmerged ] || fail "behind #110: $(state 111) $(state 112) $(state 113)"
[ "$(labels 111)$(labels 112)$(labels 113)" = "" ] || fail "another taken out"
# the four, the two in front, #110 alone, then the three behind
[ "$(runs_of "$d")" = 4 ] || fail "runs: $(runs_of "$d")"
ok "one bad member first: split, only it out, the others merged"

# 30. In the middle: the front passes and merges, then it is the only suspect
four 120 a120 fail-app a122 a123
d=$(dispatches)
drive
[ "$(labels 121)" = queue-failed ] && [ "$(state 121)" = open ] || fail "#121: $(state 121) $(labels 121)"
[ "$(state 120)$(state 122)$(state 123)" = mergedmergedmerged ] || fail "#120 $(state 120) #122 $(state 122) #123 $(state 123)"
# the four, the two in front (red), #120 alone (green: #121 is it), #122-123
[ "$(runs_of "$d")" = 4 ] || fail "runs: $(runs_of "$d")"
comments 121 | grep -q 'passed and merged without it' || fail "#121 not told why"
ok "one bad member in the middle: only it out, deduced without a run of its own"

# 31. Last: the front half and then one more pass; no run of the bad one alone
four 130 a130 a131 a132 fail-app
d=$(dispatches)
drive
[ "$(labels 133)" = queue-failed ] && [ "$(state 133)" = open ] || fail "#133: $(state 133) $(labels 133)"
[ "$(state 130)$(state 131)$(state 132)" = mergedmergedmerged ] || fail "in front of #133"
[ "$(runs_of "$d")" = 3 ] || fail "runs: $(runs_of "$d")"
ok "one bad member last: found in three runs"

# 32. Two that only fail together: the later of the two goes, the earlier
# merges, as do the others
fake set together '[["t141", "t143"]]'
four 140 a140 t141 a142 t143
drive
[ "$(labels 143)" = queue-failed ] && [ "$(state 143)" = open ] || fail "#143: $(state 143) $(labels 143)"
[ "$(state 140)$(state 141)$(state 142)" = mergedmergedmerged ] || fail "#140 $(state 140) #141 $(state 141) #142 $(state 142)"
fake set together '[]'
ok "two that fail only together: one taken out, the other merged"

# 33. A member pushed to while its group runs: it is taken out, the group's
# runs stop, the others are tested together without it
four 150 a150 a151 a152 a153
fake set hold '["a150"]'
q
old=$(ref queue/153)
git checkout -q g151
echo late > late151
git add late151
git commit -qm late
git push -q origin g151
fake sync 151
q
[ "$(labels 151)" = queue-failed ] || fail "#151 still queued after a push"
get runs | jq -e --arg s "$old" '[.[] | select(.head_sha == $s and .conclusion == "cancelled")] | length == 6' >/dev/null || fail "the group's runs not stopped"
git -C "$FAKE_ORIGIN" cat-file -e queue/153:a151 2>/dev/null && fail "#151 still in the group"
fake set hold '[]'
drive
[ "$(state 150)$(state 152)$(state 153)" = mergedmergedmerged ] || fail "the others not merged"
[ "$(state 151)" = open ] && ! has late151 || fail "#151's push landed"
ok "a member pushed to leaves; the rest are grouped again and merge"

# 34. main moves under a running group: built again on it, then merged
four 160 a160 a161 a162 a163
fake set hold '["a160"]'
q
git fetch -q origin
git checkout -q -B admin2 origin/main
echo admin > admin2.txt
git add admin2.txt
git commit -qm admin2
git push -q origin admin2:main
q
git -C "$FAKE_ORIGIN" cat-file -e queue/163:admin2.txt || fail "the group not built again on the new main"
fake set hold '[]'
drive
[ "$(state 160)$(state 163)" = mergedmerged ] && has admin2.txt || fail "not merged on the new main"
ok "main moved under a group: built again on it and tested again"

# 35. main moves while a red group is being split: what was known is dropped,
# all are grouped again on the new main
four 170 a170 a171 a172 fail-app
q
fake ci
q  # red: split, the front two running
[ -n "$(ref queue/red)" ] && [ "$(branches)" = "171 red " ] || fail "not split: $(branches)"
git fetch -q origin
git checkout -q -B admin3 origin/main
echo admin > admin3.txt
git add admin3.txt
git commit -qm admin3
git push -q origin admin3:main
q
[ -z "$(ref queue/red)" ] && [ "$(branches)" = "173 " ] || fail "the split kept across a new main: $(branches)"
drive
[ "$(labels 173)" = queue-failed ] && [ "$(state 170)$(state 172)" = mergedmerged ] || fail "#173 $(labels 173)"
ok "main moved during a split: started again from a full group"

# 36. A member that conflicts with another of its group waits for the next
# group; it goes out only if it conflicts with main
pr 180 g180 same180 one
pr 181 g181 same180 two
pr 182 g182 a182
for n in 180 181 182; do fake label $n queue; done
q
[ "$(branches)" = "182 " ] || fail "branches: $(branches)"
[ "$(labels 181)" = queue ] || fail "#181 taken out for a conflict with another queued: $(labels 181)"
git -C "$FAKE_ORIGIN" show queue/182:same180 | grep -qx one || fail "#181 in the group"
fake ci
q
q
[ "$(state 180)$(state 182)" = mergedmerged ] || fail "#180 $(state 180) #182 $(state 182)"
[ "$(labels 181)" = queue-failed ] && comments 181 | grep -q 'does not merge cleanly' || fail "#181, now conflicting with main: $(labels 181)"
ok "a conflict inside a group waits; with main it is taken out"

# 37. Changes to CI itself and what the owner marks are tested alone
pr 190 g190 a190
pr 191 g191 .github/x.py x
pr 192 g192 a192
pr 193 g193 a193
pr 194 g194 a194
for n in 190 191 192 193 194; do fake label $n queue; done
fake label 193 queue-alone
want=("190 " "191 " "192 " "193 " "194 ")
for w in "${want[@]}"; do
  q
  [ "$(branches)" = "$w" ] || fail "expected the group $w, got $(branches)"
  [ "$(git -C "$FAKE_ORIGIN" rev-parse "queue/${w% }^1")" = "$(ref main)" ] || fail "$w not alone"
  fake ci
  q
done
[ "$(state 190)$(state 191)$(state 192)$(state 193)$(state 194)" = mergedmergedmergedmergedmerged ] || fail "not all merged"
ok "a change to CI and a marked pull request are each tested alone, order kept"

# 38. A job of a group GitHub gave no machine is not a failure: its run's
# failed jobs are asked for again and the group merges
four 200 a200 a201 a202 a203
fake set no_machine '{"app.yml": 1}'
d=$(dispatches)
drive
[ "$(state 200)$(state 203)" = mergedmerged ] && [ "$(runs_of "$d")" = 1 ] || fail "no machine split or failed a group"
fake set no_machine '{}'
ok "a group's job without a machine: asked for again, nothing split, merged"

# 39. Without QUEUE_TOKEN a group's merges start nothing, and main's runs are
# asked for once, of the tree it ends on
(
  unset QUEUE_TOKEN
  four 210 a210 a211 a212 a213
  m_runs=$(main_runs)
  drive
  [ "$(($(main_runs) - m_runs))" = "$caches" ] || fail "main's runs: $(($(main_runs) - m_runs))"
  get runs | jq -e --arg s "$(ref main)" '[.[] | select(.head_branch == "main" and .head_sha == $s) | .path | ltrimstr(".github/workflows/")] | sort == ["app.yml", "proofs.yml", "storage.yml"]' >/dev/null || fail "not the three cache builds on the tree main ended on"
)
ok "a group without a token: main's runs once, on what landed"


echo "$pass passed"
