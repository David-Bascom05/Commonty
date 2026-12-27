import json,sys
from datetime import datetime as d
p=lambda s:d.fromisoformat(s.replace('Z','+00:00'))
for f in sys.argv[1:]:
    print('==',f)
    for j in json.load(open(f))['jobs']:
        if j['conclusion'] in('skipped',None): continue
        w=(p(j['started_at'])-p(j['created_at'])).total_seconds()/60; t=(p(j['completed_at'])-p(j['started_at'])).total_seconds()/60
        print(f"{j['name']:50} {j['conclusion']:9} wait {w:5.1f} work {t:5.1f}")
        if t>4:
            for s in j['steps']:
                if s.get('completed_at') and s.get('started_at'):
                    x=(p(s['completed_at'])-p(s['started_at'])).total_seconds()
                    if x>=25: print(f"      {x:5.0f}s {s['name'][:80]}")
