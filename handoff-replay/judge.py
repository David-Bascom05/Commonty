# from the log: which words not yet final could have been taken at once, and would have stayed.
# Learned on four recordings, tried on the fifth, in turn
import json,re,numpy as np
S='/tmp/claude-0/s/131226029589/scratchpad/speech/'
key=lambda u:re.sub(r'[\W_]','',u).lower()
lo=lambda p:np.log(np.clip(p,1e-4,1-1e-4)/(1-np.clip(p,1e-4,1-1e-4)))
import sys; sys.path.insert(0,'.'); from score import units as U
def rows(d):
    out=[]
    for fi,r in enumerate(json.load(open(S+d+'.out'))):
        final={}; when={}
        for t,l,s,o,h in r['finals']: final[l]=s
        steps=r['steps']; fin={}
        for l in final: fin[l]=[key(u) for u in split(final[l])]
        for t,l,s,o,h in r['finals']:
            for i in range(len(split(s))): when.setdefault((l,i),t)
        for si,(now,l,last,src,have,un,fs) in enumerate(steps):
            if last: continue
            for j,f in enumerate(fs):
                i=have+j
                if i>=len(fin[l]) or f[2]==0: 
                    continue
                out.append((fi,l,si,i,j,now+.18,when[(l,i)],key(un[i])==fin[l][i],f[0],f[1],f[2]))
    return out
def split(s):
    out=[];sp='';w=False
    for c in s:
        if c.isspace(): sp+=c; w=False
        elif '\u3400'<=c<='\u9fff': out.append(sp+c); sp=''; w=False
        elif (w or (not sp and out and (c in '.,!?;:")]}%…' or '\u3000'<=c<='\u303f' or '\uff00'<=c<='\uff0f' or '\uff1a'<=c<='\uff20'))): out[-1]+=c
        else: out.append(sp+c); sp=''; w=True
    return out
def fit(X,y,it=400):
    w=np.zeros(X.shape[1])
    for _ in range(30):
        p=1/(1+np.exp(-X@w)); g=X.T@(y-p)-1e-3*w; H=(X*(p*(1-p))[:,None]).T@X+1e-3*np.eye(len(w)); w+=np.linalg.solve(H,g)
    return w
def feat(A): return np.c_[np.ones(len(A)),lo(A[:,8]),lo(A[:,9]),np.minimum(A[:,10],6),np.minimum(A[:,4],6)]
if __name__=='__main__':
    for d in('en','zh'):
        A=np.array(rows(d),float); X=feat(A); y=A[:,7]
        P=np.zeros(len(A))
        for f in range(5): P[A[:,0]==f]=1/(1+np.exp(-X[A[:,0]==f]@fit(X[A[:,0]!=f],y[A[:,0]!=f])))
        w=fit(X,y); total=sum(len(split(s)) for r in json.load(open(S+d+'.out')) for s in {l:s for t,l,s,o,h in r['finals']}.values())
        print(d,'words',total,'chances',len(A),'stay',f"{y.mean():.2f}",'weights',np.round(w,3))
        for th in(.5,.6,.7,.8,.85,.9,.95):
            taken={};
            stepk={}
            order=np.lexsort((A[:,4],A[:,2],A[:,0]))
            stop={}
            for n in order:
                k=(A[n,0],A[n,2])
                if stop.get(k): continue
                if P[n]<th: stop[k]=1; continue
                taken.setdefault((A[n,0],A[n,1],A[n,3]),(A[n,6]-A[n,5],A[n,7]))
            g=np.array([max(v[0],0) for v in taken.values()]); bad=sum(1 for v in taken.values() if v[1]==0)
            print(f"  sure {th}: gain {g.sum()/total:.2f} s a word on average, words taken otherwise {100*bad/total:.1f}%")
