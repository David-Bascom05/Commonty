# git.commonty.org's page for an anonymous visitor, in a real browser: each
# screen draws from the site's API, the README and code are text (nothing
# in them runs), nothing loads from anywhere else, and there is no sign-in
# and no commonty:// address anywhere.
#   site-test.sh <this folder> <the page's files> <chromium>
set -eu
here=$1 files=$2 chromium=$3
export HOME=$PWD/home
mkdir -p "$HOME"
# the page's files, and the Markdown, dropdown, rules and run tests beside them
cp -r "$files" served
chmod -R u+w served
cp "$here/markdown.html" "$here/markdown-test.js" "$here/dropdowns.html" "$here/dropdowns-test.js" "$here/releases.html" "$here/releases-test.js" "$here/rules.html" "$here/rules-test.js" "$here/runs.html" "$here/runs-test.js" "$here/walk.js" served/
python3 "$here/site.py" served 8771 &
server=$!
trap 'kill $server' EXIT
for _ in $(seq 100); do curl -sf -o /dev/null http://127.0.0.1:8771/ && break; sleep 0.1; done

n=0
# show <address> <file>: the page as the browser left it, its console in <file>.log
show() {
  n=$((n + 1))
  "$chromium" --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage --mute-audio --no-first-run \
    --user-data-dir="$HOME/profile$n" --enable-logging=stderr --v=0 --virtual-time-budget=15000 \
    --dump-dom "http://127.0.0.1:8771$1" > "$2" 2> "$2.log" || { cat "$2.log"; exit 1; }
  # (the browser's own address bar is a page too, and not ours)
  if grep -E 'CONSOLE|Refused to|Content Security Policy|Uncaught' "$2.log" | grep -v ', source: chrome://'; then
    echo "$1: the page complained" >&2
    exit 1
  fi
}
has() { grep -qF -- "$2" "$1" || { echo "$1: no $2" >&2; exit 1; }; }
hasnt() { if grep -qF -- "$2" "$1"; then echo "$1: has $2" >&2; exit 1; fi; }

show /david/commonty repo.html
has repo.html 'data-drawn="code"'
has repo.html '<a href="/david" class="owner">david</a>'
has repo.html '<h1>Commonty</h1>'
has repo.html 'README.md'
has repo.html 'https://git.commonty.org/david/commonty.git'
has repo.html 'document.title = "pwned"'
hasnt repo.html '<title>pwned'
has repo.html '/image?ref=main&amp;path=docs%2Fbox.svg'
# a picture from elsewhere is a link to it, never fetched
hasnt repo.html 'src="https://elsewhere.example'
hasnt repo.html 'href="javascript:'
hasnt repo.html 'onerror'
hasnt repo.html 'commonty://'
hasnt repo.html 'class="me"'
hasnt repo.html 'Sign in'
hasnt repo.html '>Settings<'

show / home.html
has home.html 'Find code, clone it, and help build it'
has home.html 'ann/recipes'
has home.html 'All 4 repositories'
has home.html 'git clone '
hasnt home.html 'New</span>'
hasnt home.html 'sam/home-assistant'

# the whole list, one page behind
show /search all.html
has all.html '4 public repositories'
has all.html 'sam/home-assistant'

# from the front page, by clicks alone
show '/?walk' walk.html
has walk.html 'data-walk="done"' || { grep -o 'data-walk="[^"]*"' walk.html; exit 1; }

show /david/commonty/issues/1 issue.html
has issue.html 'Here too'
hasnt issue.html '<img src="x"'
hasnt issue.html '<textarea'
has issue.html 'Comments are written in the Commonty app.'

show /david/commonty/blame/src/main.rs blame.html
has blame.html 'Start &lt;here&gt;'
hasnt blame.html '<b>not bold</b>'

show /david/commonty/pulls/new new-pull.html
has new-pull.html 'Search for <b>david/commonty</b>'
has new-pull.html 'https://commonty.org/download/'

show /david/commonty/blob/src/main.rs file.html
has file.html '<span class="t k">fn main() {</span>'
has file.html '&lt;b&gt;not bold&lt;/b&gt;'
hasnt file.html '<b>not bold</b>'

show "/david/commonty/commit/f4e1770$(printf 'a%.0s' $(seq 33))" commit.html
has commit.html '&lt;img src=x onerror=alert(1)&gt;'
hasnt commit.html '<img src="x"'
has commit.html 'Why it changed, at length.'

show /david/commonty/commits commits.html
has commits.html 'Accounts design: item 3 names the role changes others make'

show '/search?q=main&type=code' search.html
has search.html '<mark>main</mark>'
has search.html 'src/main.rs'

show /ann profile.html
has profile.html '<h1>ann</h1>'
has profile.html 'recipes'

show /_/markdown.html markdown.html
has markdown.html 'MARKDOWN OK'

show /_/dropdowns.html dropdowns.html
has dropdowns.html 'DROPDOWNS OK'

show /_/releases.html releases.html
has releases.html 'RELEASES OK'

# where each notification leads
cp "$here/notices.html" "$here/notices-test.js" served/
show /_/notices.html notices.html
has notices.html 'NOTICES OK'

show /david/nothing-here missing.html
has missing.html 'Not found'

echo "the page drew $n screens for an anonymous visitor"

show /_/rules.html rules.html
has rules.html 'RULES OK'

# a member's run: the graph, the failed step, the search, stop and run again
show /_/runs.html runs.html
has runs.html 'RUNS OK'
