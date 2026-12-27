from voice import *
ramp=lambda a,b,f=1.3:(lambda s,q:1+(f-1)*min(1,max(0,(q-a)/(b-a))))
both=lambda a,b,f=1.3:(lambda s,q:max(base(f)(s,q),ramp(a,b,f)(s,q)))
show('built',base())
for a,b in((.4,1),(.5,1.5),(.5,2),(1,2),(1,3)): show(f'either: words {a} to {b} s, or waited',both(a,b))
show('always 1.3',lambda s,q:1.3)
show('always 1.5',lambda s,q:1.5)
show('built, first sound after 0.04 s',base(),first=.04)
# each recording by itself
for d,u in(('en',.24),('zh',.43)):
    o=[]
    for r in json.load(open(P+d+'.out')):
        e=ends(d,r); m=[]
        for sp in(base(),both(.5,1.5)):
            m.append(np.median([t-e(l,i) for l,i,f,a,s,t,v in run(pieces(r),u,sp) if e(l,i) is not None]))
        o.append(f"{m[0]:.2f}->{m[1]:.2f}")
    print(d,*o)
