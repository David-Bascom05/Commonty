# rnd.sh <head> <name>: the full round of one head in the worktree "one"; results in logs/<name>
S=/tmp/claude-0/s/717318220318/scratchpad; . $S/nolive.sh; unset GITHUB_TOKEN GH_TOKEN WALK_SHOT WALK_FROM WALK_UNTIL; exec 9>$S/rnd.lock; flock 9; cd $S/one; export CARGO_TERM_COLOR=never CARGO_INCREMENTAL=0; N=$2; R=$S/logs/$N; T=$S/win/target
git checkout -q --detach $1 || exit 1; H=$(git rev-parse HEAD); echo "== $H" > $R; touch core/*/src/lib.rs core/pdf/edit/src/lib.rs app/shared/*/src/lib.rs
P="-p commonty-app -p commonty-app-device -p commonty-app-git -p commonty-app-pages -p commonty-shared-pdf -p commonty-pdf -p commonty-pdf-edit -p commonty-shapes"
CARGO_TARGET_DIR=$T cargo build --locked -p commonty-app -p commonty-git -p commonty-git-testing -p commonty-agent --bins > $S/logs/${N}_b 2>&1; echo "build=$?" >> $R
B=$S/bin/$N; mkdir -p $B; cp $T/debug/{commonty-app,commonty-cli,commonty-test-agent,git-lfs-commonty,git-remote-commonty} $B/
(for x in files pages mail; do $S/walk1.sh $B/commonty-app $x $S/logs/${N}_$x >/dev/null 2>&1 & done; wait) & W=$!
bash $S/plat.sh one android ${N}a; echo "android $(cat $S/logs/${N}a.end)" >> $R; bash $S/plat.sh one windows ${N}w; echo "windows $(cat $S/logs/${N}w.end)" >> $R
CARGO_TARGET_DIR=$T cargo +1.101.0 clippy --locked $P --all-targets -- -D warnings > $S/logs/${N}l 2>&1; echo "linux clippy=$?" >> $R; wait $W
(PATH=$B:$PATH $S/walk1.sh $B/commonty-app git $S/logs/${N}_git >/dev/null 2>&1)
for x in files pages mail git; do echo "walk $x $(grep -ahE '^walk: .*(screens,|did not show)|rc=' $S/logs/${N}_$x | tail -4 | tr '\n' ' ')" >> $R; done
CARGO_TARGET_DIR=$T cargo build --locked --profile test -p commonty --bins >> $S/logs/${N}_b 2>&1
(PATH=$B:$PATH CARGO_TARGET_DIR=$T cargo test --locked --no-fail-fast $P > $S/logs/${N}t 2>&1); echo "tests $(grep -a '^test result' $S/logs/${N}t | awk '{s+=$4;f+=$6;i+=$8} END {print s, "failed", f, "ignored", i}') $(grep -aE '^test .*FAILED' $S/logs/${N}t | tr '\n' ' ')" >> $R
D=$(grep -a 'Running.*commonty_app_device' $S/logs/${N}t | sed 's/.*(\(.*\))/\1/' | head -1); M=$(mktemp -d /dev/shm/nob.XXXX); cp $D $M/t; chmod -R 755 $M; mkdir $M/tmp; chown nobody $M/tmp; echo "as a user: $(cd $M/tmp; setpriv --reuid=65534 --regid=65534 --clear-groups env HOME=$M/tmp TMPDIR=$M/tmp $M/t a_sync_that_failed_part_way_is_not_whole 2>&1 | grep -E '^test a|^test d')" >> $R; rm -rf $M
python3 -m unittest discover -s .github/tests > $S/logs/${N}p 2>&1; echo "py $(tail -1 $S/logs/${N}p) $(grep '^Ran' $S/logs/${N}p)" >> $R
echo "node $(node --test tests/web/*.test.mjs 2>&1 | grep -E '^# (pass|fail)' | tr '\n' ' ')" >> $R
rm -rf $S/er_ $S/lt_; mkdir $S/er_ $S/lt_; (cd $S/er_; echo "errors $(bash $S/one/tests/errors/errors.sh $S/one/tests/errors $S/one/app/web /opt/pw-browsers/chromium 2>&1 | tail -1 | cut -c1-200)" >> $R)
(cd $S/lt_; bash $S/one/tests/web/lists-test.sh $S/one/tests/web $S/one/app/web /opt/pw-browsers/chromium $S/one/tests/photos/serve.py > $S/logs/${N}x 2>&1; echo "lists rc=$?" >> $R)
echo "leaks $($S/gl/gitleaks git --config .gitleaks.toml --no-banner --redact --log-opts="origin/main..$H" . 2>&1 | tail -1 | sed 's/.*m//;s/\x1b.*//') wheels $(git diff --name-only origin/main...$H | grep -c '\.whl$')" >> $R
echo "main $(git merge-tree --write-tree --name-only $H origin/main | grep -c CONFLICT) conflicts" >> $R
rm -rf $B; echo done >> $R
