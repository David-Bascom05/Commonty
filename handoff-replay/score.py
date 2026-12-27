# from the end of a spoken word to: written, final, heard. A translated unit belongs to the
# spoken word at the same share of its line
import json,sys,re,difflib,numpy as np
S='/tmp/claude-0/s/131226029589/scratchpad/speech/'
han=lambda c:'\u3400'<=c<='\u9fff'
def units(s):
    out=[]
    for m in re.finditer(r"[\u3400-\u9fff]|[^\s\u3400-\u9fff，。！？、；：,.!?;:\"“”]+",s): out.append(m.group().lower())
    return out
def score(d,f,show=False):
    W=[];F=[];H=[];err=tot=0;R=[]
    for r in json.load(open(f)):
        ref=json.load(open(f"{S}{d}/{r['name']}.json"))
        lines={};first={}
        for t,l,x,last in r['phrases']:
            for i,_ in enumerate(units(x)): first.setdefault((l,i),t)
            lines[l]=x
        hyp=[(l,i,u) for l in sorted(lines) for i,u in enumerate(units(lines[l]))]
        a=[re.sub(r"\W","",w[0].lower()) for w in ref]; b=[re.sub(r"\W","",h[2]) for h in hyp]
        end={}
        ok=0
        for tag,i1,i2,j1,j2 in difflib.SequenceMatcher(None,a,b,False).get_opcodes():
            if tag=='equal': ok+=i2-i1
            if tag in('equal','replace'):
                for j in range(j1,j2): end[hyp[j][:2]]=ref[min(i2-1,i1+(j-j1)*(i2-i1)//(j2-j1))][2]
        tot+=len(a); err+=len(a)-ok
        n=lambda l:len(units(lines[l]))
        W+=[first[k]-e for k,e in end.items() if k in first]
        tr={};fin={}
        for t,l,s,over,h in r['finals']:
            for i,_ in enumerate(units(s)): fin.setdefault((l,i),t)
            tr[l]=len(units(s))
        def src(l,i):
            k=(l,min(n(l)-1,int((i+.999)*n(l)/max(tr[l],1)))); return end.get(k)
        for (l,i),t in fin.items():
            e=src(l,i)
            if e is not None: F.append(t-e)
        for l,i,t in r['spoken']:
            e=src(l,min(i,tr[l]-1))
            if e is not None: H.append(t-e); R.append((l,i,t,e))
    q=lambda x:(f"{np.median(x):.2f} / {np.percentile(x,90):.2f} (mean {np.mean(x):.2f}, {len(x)})")
    print(f"{f.split('/')[-1]:28s} misheard {100*err/tot:.0f}%  written {q(W)}  final {q(F)}  heard {q(H)}")
if __name__=='__main__':
    for a in sys.argv[1:]: score(a.split(':')[0],S+a.split(':')[1])
