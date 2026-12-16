# The map's glyphs (docs/design/photos.md, Map): protomaps' Noto Sans PBFs with
# Noto Sans CJK added where they have no glyph, one directory per font stack.
{
  stdenvNoCC,
  rustPlatform,
  fetchCrate,
  fetchFromGitHub,
  fetchurl,
  pkg-config,
  zlib,
  python3,
}:
let
  # build time only; SDF glyphs as node-fontnik makes them (24 px, radius 8, cutoff 0.25).
  # pbf_font_tools only exposes FreeType with its bundled copy, built from freetype-sys' sources
  build-pbf-glyphs = rustPlatform.buildRustPackage rec {
    pname = "build_pbf_glyphs";
    version = "1.5.1";
    src = fetchCrate {
      inherit pname version;
      hash = "sha256-o2MmhxvhB8SKWjLhYiefTEb9ePDgXmhi5spO5PFA9/o=";
    };
    cargoHash = "sha256-ihRPvV8tvmfmcHZncX0lBlyyJwvf4fwQhaBFsFjbY8s=";
    # the bundled libpng includes zlib.h; libz-sys links nixpkgs' zlib
    nativeBuildInputs = [ pkg-config ];
    buildInputs = [ zlib ];
    doCheck = false;
  };

  base = fetchFromGitHub {
    owner = "protomaps";
    repo = "basemaps-assets";
    rev = "028c18f713baecad011301ff7a69acc39bcc2ae7";
    hash = "sha256-P52xWPZr59voAumONX/n8g15xxqgqyXYIRoZmNSawAw=";
  };

  # Noto Sans CJK 2.004 (tag Sans2.004); the Simplified Chinese fonts carry kana and Hangul too
  cjkFont =
    weight: hash:
    fetchurl {
      url = "https://raw.githubusercontent.com/notofonts/noto-cjk/523d033d6cb47f4a80c58a35753646f5c3608a78/Sans/OTF/SimplifiedChinese/NotoSansCJKsc-${weight}.otf";
      inherit hash;
    };
  cjkRegular = cjkFont "Regular" "sha256-LHYlT2/Def3fzgp+hPtThbsTXT45kpT27rZoDQNlt0s=";
  cjkMedium = cjkFont "Medium" "sha256-yglPawAB+wSMo53deXoM2wF54eVcZWHhEcScPmph17c=";

  cjk = stdenvNoCC.mkDerivation {
    name = "noto-sans-cjk-glyphs";
    dontUnpack = true;
    nativeBuildInputs = [ build-pbf-glyphs ];
    buildPhase = ''
      mkdir fonts
      ln -s ${cjkRegular} fonts/NotoSansCJKsc-Regular.otf
      ln -s ${cjkMedium} fonts/NotoSansCJKsc-Medium.otf
      build_pbf_glyphs fonts $out
    '';
    dontInstall = true;
  };
in
stdenvNoCC.mkDerivation {
  name = "map-glyphs";
  dontUnpack = true;
  nativeBuildInputs = [ python3 ];
  buildPhase = ''
    python3 -I ${./merge.py} ${base}/fonts ${cjk} $out
  '';
  dontInstall = true;
  passthru = { inherit build-pbf-glyphs cjk; };
}
