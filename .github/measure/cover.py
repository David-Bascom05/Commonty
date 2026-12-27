import sys,importlib.util,os,json,functools; sys.dont_write_bytecode=True
s=importlib.util.spec_from_file_location('v','.github/vm-plan.py'); v=importlib.util.module_from_spec(s); s.loader.exec_module(v)
sys.path.insert(0,'.github'); import kept,nixchecks
s=importlib.util.spec_from_file_location('c','.github/nix-crates.py'); c=importlib.util.module_from_spec(s); s.loader.exec_module(c)
F=v.changes.tests(); names=[n for n in F if not n.startswith('ci-vm-windows')]
def drv(n): return kept.out_of('nix','path-info','--derivation',f'{v.flake()}#checks.x86_64-linux.{n}.driver').strip()
d=v.side_by_side({n:v.size(F[n]) for n in names if F[n]!='updates'}|{'rollout':8},drv)
T={n:set(c.outside(kept.out_of('nix-store','-qR',p).split())) for n,p in d.items()}
print('tests',len(T),'crates in all',len(set().union(*T.values())),flush=True)
json.dump({n:sorted(x) for n,x in T.items()},open('../q/tcr.json','w'))
