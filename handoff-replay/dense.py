from voice import *
D=json.load(open(P+'meet.pace.out'))
def anchor(r):
    w={};n={};tr={}
    for t,l,x,_ in r['phrases']:
        for i,_u in enumerate(units(x)): w.setdefault((l,i),t)
        n[l]=len(units(x))
    for t,l,s,o,_ in r['finals']: tr[l]=len(units(s))
    return lambda l,i: w.get((l,min(n[l]-1,int((i+.999)*n[l]/max(tr[l],1))))) if n.get(l) else None
ramp=lambda a,b,f:(lambda s,q:max(base(f)(s,q),1+(f-1)*min(1,max(0,(q-a)/(b-a)))))
for r in D:
    m=sum(p[3]-p[2] for p in pieces(r)); print(r['name'],m,'English words in 120 s; the voice at its own speed fills',f"{100*m*.43/120:.0f}%")
for name,sp in(('before: waited, to 1.3',base()),('new pacing, to 1.3',ramp(.5,1.5,1.3)),('always 1.3',lambda s,q:1.3),('new pacing, to 1.5',ramp(.5,1.5,1.5)),('to 1.3, 1.6 when over 3 s wait',lambda s,q:1.3+.3*min(1,max(0,(q-3)/3)) if q>3 else ramp(.5,1.5,1.3)(s,q))):
    H=[];per=[];V=[]
    for r in D:
        e=anchor(r); h=[(t-e(l,i),v) for l,i,f,a,s,t,v in run(pieces(r),.43,sp) if e(l,i) is not None]; H+=[x[0] for x in h];V+=[x[1] for x in h];per.append(f"{np.median([x[0] for x in h]):.1f}")
    print(f"{name:34s} {np.median(H):.2f} / {np.percentile(H,90):.2f}  each {per}  over 1.3: {100*np.mean(np.array(V)>1.31):.0f}%")
