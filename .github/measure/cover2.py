import sys; sys.dont_write_bytecode=True; sys.path.insert(0,'.github')
import importlib.util,json,kept
s=importlib.util.spec_from_file_location('c','.github/nix-crates.py'); c=importlib.util.module_from_spec(s); s.loader.exec_module(c)
json.dump([p[:-2] for p in c.crates()],open('../q/ccr.json','w'))
