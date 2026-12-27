import sys,json,importlib.util; sys.dont_write_bytecode=True
s=importlib.util.spec_from_file_location('v','.github/vm-plan.py'); v=importlib.util.module_from_spec(s); s.loader.exec_module(v); changes=v.changes
F=changes.tests(); T=json.load(open('.github/vm-times.json'))
A=changes.parts_of(sorted(n for n in F if not n.startswith('ci-vm-windows') and n!=changes.IMAGE),F)
print(len(A),'units; without a time:',[t['name'] for t in A if t['name'] not in T],'; unknown:',[n for n in T if n not in {t['name'] for t in A}])
for some in (A,[t for t in A if F[t['check']]=='git'],[t for t in A if F[t['check']] in('ci','git','storage')],A[:1],[]):
    m=v.shared(some,F,T); print(len(some),'->',len(m),'machines',[round(v.cost(x,F,T)/60) for x in m],'most',max(map(len,m),default=0))
for x in v.shared(A,F,T): print('  ',', '.join(t['name'] for t in x))
