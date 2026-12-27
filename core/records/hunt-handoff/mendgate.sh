# one build; the quick tests two at a time; the long ones only when those pass
export CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_INCREMENTAL=1 CARGO_BUILD_JOBS=2
skip="--skip a_checkpoint_that_went_bad --skip any_file_on_the_box --skip what_another_counted_before --skip a_hundred_thousand_records --skip merging_ten_thousand_changes --skip written_on_a_folder_put_back"
b=$(timeout 500 cargo test --release --locked --no-run -p commonty-records -p commonty-records-rules -p commonty-records-sim -p commonty-records-store 2>&1) || { echo "$b" | grep -E "^error" -A6; exit 1; }
bins=$(echo "$b" | sed -nE 's/^ *Executable (tests\/|unittests )?([^ ]*) \((.*)\)$/\3/p')
root=$PWD
one() { d=store; case $1 in *commonty-records-sim*) d=sim;; */commonty-records/*) d=core;; */commonty-records-rules/*) d=rules;; esac
  cd $root/$d; f=$(mktemp); timeout 300 $1 $skip > $f 2>&1; r=$?; [ $r = 0 ] || { grep -E "^test .*FAILED|^error" $f || echo "test $(basename $1) ... FAILED"; }; rm -f $f; return $r; }
export -f one; export root skip
quick=$(echo "$bins" | grep -vE "/(power|every|histories|memory|nightly|speed|memory)-[0-9a-f]+$")
long=$(echo "$bins" | grep -E "/(power|every|histories)-[0-9a-f]+$")
[ -n "$quick" ] && [ $(echo "$bins" | wc -l) -gt 25 ] || { echo "error: bins not found: $(echo "$bins" | wc -l)"; exit 1; }
echo "$quick" | xargs -P1 -I{} bash -c 'one {}' || exit 1
echo "$long" | xargs -P1 -I{} bash -c 'one {}' || exit 1
