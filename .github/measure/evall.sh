cd /tmp/claude-0/s/347666315134/scratchpad/vm; names=$(python3 -B - <<'P'
import sys; sys.path.insert(0,'.github')
import changes
print(" ".join('"%s"'%n for n in changes.tests() if not n.startswith("ci-vm-windows") and n!=changes.IMAGE))
P
)
ref="git+file://$PWD?shallow=1&rev=$(git rev-parse HEAD)"
/usr/bin/time -f "wall %e s, user %U, peak %M kB" nix eval --json --no-write-lock-file "$ref#checks.x86_64-linux" --apply "cs: builtins.listToAttrs (map (n: { name = n; value = let c = cs.\${n}; in { test = c.drvPath; drv = c.driver.drvPath; driver = c.driver.outPath; container = c.config.containers != { }; }; }) [ $names ])" > ../q/evall.json 2> ../q/evall.err
tail -3 ../q/evall.err; python3 -c "import json;d=json.load(open('../q/evall.json'));print(len(d),'tests')"
