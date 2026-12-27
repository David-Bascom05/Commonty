# fin.sh <part> <log name> <title>: if its round is wholly green, writes the checks into the PR text and publishes; else says what is red
S=/tmp/claude-0/s/717318220318/scratchpad; R=$S/logs/$2; H=$(git -C $S/ed rev-parse claude/commonty-pdf-$1)
bad=""; need(){ grep -qE "$1" $R || bad="$bad [$1]"; }
need "^== $H"; need '^build=0'; need '^android rc=0'; need '^windows rc=0'; need '^linux clippy=0'
for w in files pages mail git; do need "^walk $w .*no errors.*rc=0"; done
need '^tests [0-9]+ failed [01] '; need 'as a user: test .*a_sync_that_failed_part_way_is_not_whole \.\.\. ok'; need '^py OK'; need '^node .*# fail 0'; need '^errors ERRORS OK'; need '^lists rc=0'; need 'wheels 0'; need '^main 0 conflicts'
f=$(grep -oE '^tests [0-9]+ failed [0-9]+' $R | awk '{print $4}'); [ "$f" = 1 ] && { grep -q 'tests .*a_sync_that_failed_part_way_is_not_whole \.\.\. FAILED' $R || bad="$bad [another test]"; }
[ -n "$bad" ] && { echo "RED:$bad"; cat $R; exit 1; }
n(){ grep "^walk $1" $R | grep -oE '[0-9]+ screens' | head -1 | cut -d' ' -f1; }; p=$(grep -oE '^tests [0-9]+' $R | cut -d' ' -f2); i=$(grep -oE 'ignored [0-9]+' $R | head -1 | cut -d' ' -f2)
B=$S/pr-$1.full.md; { cat $S/pr-$1.md; cat <<T
**Checks on \`$H\`**
- Clippy 1.101 with \`-D warnings\`: Linux, Windows (MinGW) and Android.
- Rust tests: $p pass, $i marked ignored did not run.$([ "$f" = 1 ] && echo " One more fails only as root and passes as an ordinary user.")
- Walks without errors: Files $(n files) screens, Pages $(n pages), Mail $(n mail), Git $(n git). The new steps are in the Files walk.
- \`.github/tests\`, page tests and gitleaks.
- Not run: GitHub's own checks, the Nix builds and a phone.

Lands after #1650${4:+ and $4}, which it contains with everything before it.
T
} > $B; bash $S/pub.sh $1 "$3" $B; echo "$p tests; files $(n files) pages $(n pages) mail $(n mail) git $(n git)"
