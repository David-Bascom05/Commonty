# from when a heard word was WRITTEN to when its translation is final and heard (no word times here)
import json,sys,numpy as np
from score import units,S as P
for f in sys.argv[1:]:
    F=[];H=[];per=[]
    for r in json.load(open(P+f)):
        w={};n={};tr={};fin={};h=[]
        for t,l,x,last in r['phrases']:
            for i,_ in enumerate(units(x)): w.setdefault((l,i),t)
            n[l]=len(units(x))
        for t,l,s,o,_ in r['finals']:
            for i,_ in enumerate(units(s)): fin.setdefault((l,i),t)
            tr[l]=len(units(s))
        at=lambda l,i: w[(l,min(n[l]-1,int((i+.999)*n[l]/max(tr[l],1))))]
        F+=[t-at(l,i) for (l,i),t in fin.items() if n.get(l)]
        h=[t-at(l,min(i,tr[l]-1)) for l,i,t in r['spoken'] if n.get(l) and tr[l]]; H+=h; per.append(f"{np.median(h):.2f}" if h else '-')
    q=lambda x:f"{np.median(x):.2f} / {np.percentile(x,90):.2f}"
    print(f"{f:20s} after written: final {q(F)}  heard {q(H)}  each {per}  {len(H)} words")
