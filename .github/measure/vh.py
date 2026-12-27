# grouping by folder with a fixed table, against the best by build sets
import re,sys
exec(open('vg.py').read().split('for K in')[0])
sys.path.insert(0,'../vm/.github'); 
import importlib; changes=importlib.import_module('changes'); F=changes.tests()
fold=lambda n: F[re.match(r'vm \(([\w-]+)\)',n)[1]]
rows=sorted(D,key=lambda n:(fold(n),n))
for n in rows: print(fold(n),n,round(test[n]),len(D[n]))
for K in (10,12):
    # plan's own model: a folder's build counts once a machine, at its largest test
    B=lambda n:len(D[n])*sec
    def model(g):
        f={}
        for n in g: f[fold(n)]=max(f.get(fold(n),0),B(n))
        big=max(f.values(),default=0); return sum(test[n] for n in g)+EV*len(g)+big+0.35*(sum(f.values())-big)
    G=[[] for _ in range(K)]
    for n in sorted(D,key=lambda n:-(test[n]+B(n))):
        g=min(G,key=lambda g:model(g+[n])); g.append(n)
    c=sorted(map(cost,G)); print(K,'by the fixed model: longest',round(c[-1]/60),'shortest',round(c[0]/60),'sum',round(sum(c)/60),'most tests',max(map(len,G)))
