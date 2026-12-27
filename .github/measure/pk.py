import sys,json,subprocess,os; sys.dont_write_bytecode=True; sys.path.insert(0,'.github')
import importlib.util,kept
s=importlib.util.spec_from_file_location('c','.github/nix-crates.py'); c=importlib.util.module_from_spec(s); s.loader.exec_module(c)
T=json.load(open('../q/tcr.json')); K=set(json.load(open('../q/ccr.json'))); M=set().union(*map(set,T.values()))-K
for p in ['git-box','git','git-testing','control-agent','accounts','storage','mail','games','compute','buckets','network','transport','ci','commonty']:
    try: d=kept.out_of('nix','path-info','--derivation',f'{c.ROOT}#{p}').strip()
    except subprocess.CalledProcessError: print(p,'-'); continue
    x=set(c.outside(kept.out_of('nix-store','-qR',d).split())); print(p,len(x),'closes',len(x&M),'adds needlessly',len(x-K-M))
    M-=x
print('left',len(M),{n:len(set(x)&M) for n,x in T.items() if set(x)&M})
