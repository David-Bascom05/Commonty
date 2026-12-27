# seconds and steps of each section, from walk logs: sec.py <log>...
import re,sys,collections
src=open('/home/user/Commonty/app/tauri/src/walk.rs').read()
def marks(n):
    m=re.search(n+r'[^=]*= &?\[(.*?)\n\];',src,re.S); return dict(re.findall(r'\("(\w+)", "(\w+)"\)',m[1]))
M={**marks('DESKTOP_SECTIONS'),**marks('PHONE_SECTIONS')}
tot=collections.Counter(); n=collections.Counter()
for f in sys.argv[1:]:
    prev=0; sec='shell'
    for l in open(f,errors='replace'):
        m=re.search(r'walk: ([A-Z]\w+) \((\d+) s\)',l)
        if not m: continue
        t=int(m[2])
        if t<prev: prev=0
        if m[1] in M: sec=M[m[1]]
        s='org' if m[1].startswith('Org') else sec
        tot[s]+=t-prev; n[s]+=1; prev=t
for s,x in tot.most_common(): print(f'{s:10} {n[s]:4} steps {x:5} s {x/60:5.1f} min {x/n[s]:.2f}')
print('all',sum(n.values()),sum(tot.values()),round(sum(tot.values())/sum(n.values()),2))
