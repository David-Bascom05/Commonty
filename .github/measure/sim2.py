import sys,json,importlib.util; sys.dont_write_bytecode=True
s=importlib.util.spec_from_file_location('v','.github/vm-plan.py'); v=importlib.util.module_from_spec(s); s.loader.exec_module(v); c=v.changes
F=c.tests(); B=json.load(open('.github/vm-times.json')); N=json.load(open('../q/tcr.json')); K=set(json.load(open('../q/ccr.json')))
def less(name,b):
    n=name.split(' (')[0]; x=N.get(n) or N['rollout'] if F.get(n)=='updates' else N.get(n,[])
    k=len(set(x)&K); return b if not k else max(5,b-k)+130
cached={k:[t,less(k,b)] for k,(t,b) in B.items()}
json.dump(cached,open('../q/cached.json','w'))
for label,T0 in (('as now',B),('crates kept',cached)):
  for split in (False,True):
    T=dict(T0); A=[t for t in c.parts_of(sorted(n for n in F if not n.startswith('ci-vm-windows') and n!=c.IMAGE),F) if t['check']!='storage-mixed']
    b=T.pop('storage-mixed')[1]
    P={'released-worker':450,'this-worker':462,'updates':996} if split else {'':1187}
    for p,s in P.items():
        n=f'storage-mixed ({p})' if p else 'storage-mixed'; T[n]=[s,b]; A.append({'name':n,'check':'storage-mixed','part':p})
    m=v.shared(A,F,T); q=[round(v.cost(x,F,T)/60,1) for x in m]
    print(label,'split' if split else 'whole',len(m),'machines, longest',q[0],'sum',round(sum(q)),q)

