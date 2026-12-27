import datetime as D
from w import J
from collections import defaultdict
runs=defaultdict(list)
for c,s,e,n,r,i,k,l in J:
    if s and e<9e12 and r[0] in('app','os','storage','vm','proofs') and r[1]!='main' or (r[0] in('app','storage','os','vm') and i in(51953630109,51953632661,51953640491,51953642967)): runs[(r,i)].append((c,s,e,n,k))
for (r,i),js in sorted(runs.items(),key=lambda x:min(j[0] for j in x[1])):
    t0=min(j[0] for j in js); end=max(j[2] for j in js)
    print(f'{r[0]} {r[1]} {i}: {(end-t0)/60:.1f} min')
    for c,s,e,n,k in sorted(js,key=lambda j:-j[2])[:5]: print(f'    {n[:44]:44} ready {(c-t0)/60:5.1f} waited {(s-c)/60:5.1f} ran {(e-s)/60:5.1f} ends {(e-t0)/60:5.1f} {k}')
