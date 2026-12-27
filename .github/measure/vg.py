import json,glob,re,os,subprocess,statistics as s,collections
from concurrent.futures import ThreadPoolExecutor
from vt import T,M,t
# newest job that ran, per test
last={}
for f in glob.glob('vj/*.json'):
    for j in json.load(open(f)).get('jobs',[]):
        if j['name'].startswith('vm (') and j['conclusion']=='success' and any(x['name']=='The test' and x['conclusion']=='success' for x in j['steps']):
            if j['id']>last.get(j['name'],{'id':0})['id']: last[j['name']]=j
def log(j):
    p=f"vl/{j['id']}.log"
    if not os.path.exists(p) or not os.path.getsize(p):
        open(p,'w').write(subprocess.run(['gh','api',f"repos/David-Bascom05/commonty/actions/jobs/{j['id']}/logs"],capture_output=True,text=True).stdout)
    return set(d[33:] for d in re.findall(r"building '/nix/store/([a-z0-9]{32}-[^']+)\.drv'",open(p,errors='replace').read()))
with ThreadPoolExecutor(10) as ex: D=dict(zip(last,ex.map(log,last.values())))
D={n:{x for x in d if not re.search(r'\.(tar\.gz|crate|tgz)$',x)} for n,d in D.items() if n!='vm (storage-mixed)'}
test={n:s.median(T[n]) for n in D}; make={n:s.median(M[n]) for n in D}
print(len(D),'test',round(sum(test.values())/60),'make',round(sum(make.values())/60),'min; builds',sum(map(len,D.values())),'distinct names',len(set().union(*D.values())))
# seconds per build, from the jobs with many
EV=40; sec=s.median((make[n]-EV)/len(D[n]) for n in D if len(D[n])>400); print('seconds a build',round(sec,2))
def cost(g): return sum(test[n] for n in g)+len(set().union(*(D[n] for n in g)))*sec+EV*len(g)
for K in (8,10,12,14):
    G=[[] for _ in range(K)]
    for n in sorted(D,key=lambda n:-(test[n]+len(D[n])*sec)):
        b=min(G,key=lambda g:cost(g+[n])+0.0*len(g)); b.append(n)
    # improve by moves
    for _ in range(60):
        w=max(G,key=cost); best=None
        for n in w:
            for g in G:
                if g is w: continue
                a=max(cost([x for x in w if x!=n]) if len(w)>1 else 0,cost(g+[n]))
                if a<cost(w)-1 and (best is None or a<best[0]): best=(a,n,g)
        if not best: break
        w.remove(best[1]); best[2].append(best[1])
    c=sorted(map(cost,G)); print(K,'machines: longest',round(c[-1]/60),'shortest',round(c[0]/60),'machine minutes',round(sum(c)/60))
print('one machine a test:',round(sum(test[n]+make[n] for n in D)/60),'machine minutes, longest',round(max(test[n]+make[n] for n in D)/60))
