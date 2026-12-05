# git.commonty.org's page: the kit, the fonts, the Git screens and site/,
# which boxes serve at /_/ (docs/design/git.md, Pages)
{ runCommand }:
runCommand "commonty-git-site" { } ''
  mkdir -p $out/screens
  cp -r ${./web/kit} $out/kit
  cp -r ${./web/fonts} $out/fonts
  cp -r ${./web/screens/git} $out/screens/git
  cp -r ${./web/site} $out/site
  cp ${./web/app.css} $out/app.css
''
