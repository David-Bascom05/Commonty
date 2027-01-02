# The app on a made-up account and made-up photos, to click through what is not
# merged yet:  nix run .#preview [<folder>]
# The first run makes the photos (world.py) and fetches the models (models.py,
# about 2 GB), and is the only one that needs a network: the app itself is started without one. Start afresh by deleting the
# folder. The feature `preview` is in this build alone (.github/tests/test_preview.py).
{
  lib,
  writeShellApplication,
  python3,
  bubblewrap,
  ffmpeg-headless,
  libheif,
  openssh,
  commonty-app,
}:
let
  app = commonty-app.overrideAttrs (o: {
    pname = "commonty-preview";
    cargoBuildFeatures = o.cargoBuildFeatures ++ [ "preview" ];
  });
in
writeShellApplication {
  name = "commonty-preview";
  runtimeInputs = [
    (python3.withPackages (p: [
      p.numpy
      p.pillow
    ]))
    bubblewrap
    ffmpeg-headless
    (lib.getBin libheif)
    openssh
  ];
  text = ''
    home=''${1:-''${XDG_CACHE_HOME:-$HOME/.cache}/commonty-preview}
    mkdir -p "$home"
    home=$(realpath "$home")
    if [ ! -e "$home/world/world.json" ]; then
      echo "Making the photos: a few minutes, this once"
      PREVIEW_FONT=${../../../core/fonts/files/Heebo.ttf} python3 ${./.}/world.py "$home"
    fi
    # without them the rest works: another start tries again
    python3 ${./.}/models.py "$home" ${../../../core/looks/convert.py} || echo "Some models are missing: search by what a photo shows, People or Portrait may not work"
    COMMONTY_PREVIEW_HOME=$home exec bwrap --dev-bind / / --unshare-net -- ${lib.getExe app} --preview
  '';
}
