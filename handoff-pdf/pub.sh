# pub.sh <branch part> <title> <body file>: gitleaks, push, draft PR
S=/tmp/claude-0/s/717318220318/scratchpad; cd $S/ed; b=claude/commonty-pdf-$1; H=$(git rev-parse $b)
git fetch -q origin main; $S/gl/gitleaks git --config .gitleaks.toml --no-banner --redact --log-opts="origin/main..$H" . 2>&1 | grep -q 'no leaks found' || { echo LEAKS; exit 1; }
[ $(git log --format='%an <%ae>|%cn <%ce>%n%b' origin/main..$H | grep -ciE 'co-authored|claude-session|generated with') = 0 ] || { echo ATTRIBUTION; exit 1; }
grep -q "$H" $3 || { echo "the text names another head"; exit 1; }
git push -q -u origin $b 2>&1 | grep -v '^remote' ; git ls-remote origin refs/heads/$b
n=$(gh api "repos/David-Bascom05/Commonty/pulls?state=open&head=David-Bascom05:$b" --jq '.[0].number // empty')
if [ -n "$n" ]; then gh api -X PATCH repos/David-Bascom05/Commonty/pulls/$n -F body=@$3 --jq '"#\(.number) \(.head.sha) draft=\(.draft)"'; else
gh api -X POST repos/David-Bascom05/Commonty/pulls -f title="$2" -f head=$b -f base=next-base -F body=@$3 -F draft=true --jq '"#\(.number) \(.head.sha) draft=\(.draft)"'
fi
