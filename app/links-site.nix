# The page a link opens (docs/design/links.md): the kit, the fonts, what a file
# is by its name, and app/links-site. A box's door serves these files and no
# other, under /_/: the `.gz` beside a script or a style is what it sends to a
# browser that takes it. On a poor line every byte is waited for: the kit's
# styles are only those this page has something for (links-site.py), and each
# file stays a file of its own, without its comments and long names
{
  runCommand,
  esbuild,
  python3,
}:
runCommand "commonty-links-site" { nativeBuildInputs = [ esbuild python3 ]; } ''
  mkdir -p $out/shared
  cp -r ${./web/kit} $out/kit
  cp -r ${./web/fonts} $out/fonts
  cp ${./web/shared/kinds.js} $out/shared/kinds.js
  mkdir -p $out/shared/kit
  cp ${./web/shared/kit/tones.js} $out/shared/kit/tones.js
  cp -r ${./links-site} $out/site
  cp ${./links-site/index.html} $out/index.html
  chmod -R u+w $out
  python3 ${./links-site.py} $out
  cd $out
  find . -name '*.js' -o -name '*.css' | xargs esbuild --minify --charset=utf8 --log-level=warning --allow-overwrite --outbase=. --outdir=.
  find . -name '*.js' -o -name '*.css' | xargs gzip -9nk
''
