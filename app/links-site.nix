# The page a link opens (docs/design/links.md): the kit, the fonts, what a file
# is by its name, and app/links-site. A box's door serves these files and no
# other, under /_/: the `.gz` beside a script or a style is what it sends to a
# browser that takes it, a third of the bytes on a poor line
{ runCommand }:
runCommand "commonty-links-site" { } ''
  mkdir -p $out/shared
  cp -r ${./web/kit} $out/kit
  cp -r ${./web/fonts} $out/fonts
  cp ${./web/shared/kinds.js} $out/shared/kinds.js
  mkdir -p $out/shared/kit
  cp ${./web/shared/kit/tones.js} $out/shared/kit/tones.js
  cp -r ${./links-site} $out/site
  cp ${./links-site/index.html} $out/index.html
  chmod -R u+w $out
  find $out -name '*.js' -o -name '*.css' | xargs gzip -9nk
''
