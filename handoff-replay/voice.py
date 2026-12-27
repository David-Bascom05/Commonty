# the voice's queue again, with its rules as parameters; `parts` says where the time after "final" goes
import json,re,sys,numpy as np
sys.path.insert(0,'/tmp/claude-0/s/131226029589/scratchpad'); from score import units,S as P
import difflib
def ends(d,r):
    ref=json.load(open(f"{P}{d}/{r['name']}.json")); lines={}
    for t,l,x,last in r['phrases']: lines[l]=x
    hyp=[(l,i,u) for l in sorted(lines) for i,u in enumerate(units(lines[l]))]
    a=[re.sub(r"\W","",w[0].lower()) for w in ref]; b=[re.sub(r"\W","",h[2]) for h in hyp]; end={}
    for tag,i1,i2,j1,j2 in difflib.SequenceMatcher(None,a,b,False).get_opcodes():
        if tag in('equal','replace'):
            for j in range(j1,j2): end[hyp[j][:2]]=ref[min(i2-1,i1+(j-j1)*(i2-i1)//(j2-j1))][2]
    n={l:len(units(x)) for l,x in lines.items()}; tr={}
    for t,l,s,o,h in r['finals']: tr[l]=len(units(s))
    return lambda l,i: end.get((l,min(n[l]-1,int((i+.999)*n[l]/max(tr[l],1)))))
def pieces(r):
    have={};out=[]
    for t,l,s,o,h in r['finals']:
        n=len(units(s)); k=have.get(l,0)
        if n>k: out.append((t,l,k,n)); have[l]=n
    return out
def run(ps,unit,speed,first=.08,lead=.15):
    # speed(seconds waited, words waiting) -> times its own speed
    H=[];w=[];i=0;busy=0;free=0;now=0
    while i<len(ps) or w:
        if not w: now=max(now,ps[i][0])
        now=max(now,free)
        while i<len(ps) and ps[i][0]<=now: w.append(ps[i]); i+=1
        if not w: continue
        words=[(l,k,t) for t,l,a,b in w for k in range(a,b)]; v=speed(now-w[0][0],len(words)*unit); w=[]
        start=max(busy,now+first); t=start
        for l,k,f in words: t+=unit/v; H.append((l,k,f,now,start,t,v))
        busy=t; free=max(t-lead,now+.01)
    return H
base=lambda f=1.3,c=1.0,b=1.0: (lambda s,q: b+(f-b)*min(s,c)/c)
def show(name,speed,**k):
    line=f"{name:44s}"
    for d,u in(('en',.24),('zh',.43)):
        D=[];V=[];Q=[[],[],[]]
        for r in json.load(open(P+d+'.out')):
            e=ends(d,r)
            for l,i,f,a,s,t,v in run(pieces(r),u,speed,**k):
                x=e(l,i)
                if x is None: continue
                D.append(t-x);V.append(v);Q[0].append(a-f);Q[1].append(s-a);Q[2].append(t-s)
        line+=f" {np.median(D):.2f} / {np.percentile(D,90):.2f}  wait {np.mean(Q[0]):.2f} start {np.mean(Q[1]):.2f} say {np.mean(Q[2]):.2f} fast {100*np.mean(np.array(V)>1.2):2.0f}% |"
    print(line)
if __name__=='__main__':
    show('built: 1.0 to 1.3 over 1 s',base())
    show('1.0 to 1.3 over 0.5 s',base(c=.5))
    show('always 1.3',lambda s,q:1.3)
    show('1.15 to 1.3 over 0.5 s',base(b=1.15,c=.5))
    show('by what waits: 1.3 if over 1 s of words',lambda s,q:1+.3*min(1,max(0,(q-.4)/.6)))
    show('built, next asked 0.3 s before the end',base(),lead=.3)
    show('no voice time at all but its first sound',lambda s,q:1e6)
