{ pkgs, lean }:
pkgs.stdenvNoCC.mkDerivation {
  name = "commonty-ci-dependency-guard";
  src = pkgs.lib.fileset.toSource {
    root = ./.;
    fileset = pkgs.lib.fileset.unions [
      ./DependencyClosure.lean
      ./Main.lean
      ./Audit.lean
      ./lakefile.toml
      ./lake-manifest.json
      ./lean-toolchain
    ];
  };
  nativeBuildInputs = [
    lean
    pkgs.stdenv.cc
  ];
  dontConfigure = true;
  buildPhase = ''
    lake build
    lake env lean Audit.lean > audit.txt
    test "$(wc -l < audit.txt)" = 3
    if grep -Ev "^'DependencyClosure\\.[^']+' (does not depend on any axioms|depends on axioms: \\[(propext|Classical\\.choice|Quot\\.sound)(, (propext|Classical\\.choice|Quot\\.sound))*\\])$" audit.txt | grep -q .; then
      cat audit.txt
      exit 1
    fi
  '';
  installPhase = ''
    mkdir -p "$out/bin" "$out/share"
    cp .lake/build/bin/closure-guard "$out/bin/"
    cp audit.txt "$out/share/dependency-axioms.txt"
  '';
}
