import json,glob,sys
from w import P
want=sys.argv[1]; mn=float(sys.argv[2])
for f in sorted(glob.glob('j-*.json')):
    for j in json.load(open(f))['jobs']:
        if j['name'].startswith(want) and j['conclusion']=='success':
            print(j['id'],j['run_id'],j['name'],round((P(j['completed_at'])-P(j['started_at']))/60,1),'|',', '.join(f"{s['name'][:40]} {P(s['completed_at'])-P(s['started_at']):.0f}" for s in j['steps'] if s.get('completed_at') and s.get('started_at') and P(s['completed_at'])-P(s['started_at'])>=mn))
