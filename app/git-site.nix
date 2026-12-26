# git.commonty.org's page: the kit, the fonts, the Git screens with what they
# share with other apps' (a change drawn in pieces), and site/,
# which boxes serve at /_/ (docs/design/git.md, Pages)
{ runCommand }:
runCommand "commonty-git-site" { } ''
  mkdir -p $out/screens
  cp -r ${./web/kit} $out/kit
  cp -r ${./web/fonts} $out/fonts
  cp -r ${./web/screens/git} $out/screens/git
  mkdir -p $out/shared/preview
  cp ${./web/shared/preview/pieces.js} $out/shared/preview/pieces.js
  cp -r ${./site} $out/site
  cp ${./web/app.css} $out/app.css
''
