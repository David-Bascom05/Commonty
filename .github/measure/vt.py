import json,glob,collections,statistics as s
from datetime import datetime as D
t=lambda x:D.fromisoformat(x.replace('Z','+00:00')).timestamp()
T=collections.defaultdict(list); M=collections.defaultdict(list)
for f in glob.glob('vj/*.json'):
    for j in json.load(open(f)).get('jobs',[]):
        if not j['name'].startswith('vm (') or j['conclusion']!='success': continue
        st={x['name']:x for x in j['steps']}
        x=st.get('The test')
        if x and x['conclusion']=='success' and x.get('started_at'):
            T[j['name']].append(t(x['completed_at'])-t(x['started_at']))
            m=next((y for n,y in st.items() if 'vm-plan.py make' in n),None)
            if m: M[j['name']].append(t(m['completed_at'])-t(m['started_at']))
if __name__=='__main__':
    for n in sorted(T,key=lambda n:-s.median(T[n])): print(f"{n:42} n={len(T[n]):2} test median {s.median(T[n]):5.0f} max {max(T[n]):5.0f}  make {s.median(M[n] or [0]):5.0f}")
    print(len(T),'jobs, sum of medians',round(sum(s.median(v) for v in T.values())/60),'min')
