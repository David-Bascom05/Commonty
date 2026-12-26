import re,json,sys
import os; S=os.environ['S']+'/';h=sys.argv[1]
bad={};cur=None
for l in open(S+h+'.txt'):
    m=re.match(r'(?:BAD|ok ) (\S+):',l)
    if m: cur=m[1]
    m=re.match(r'\s+jump (\d+) ',l)
    if m: bad.setdefault(cur,[]).append(int(m[1]))
for f,js in bad.items():
    for l in open(S+h+'/'+f+'.log',errors='replace'):
        m=re.search(r'jump (\{.*\})',l)
        if m and (j:=json.loads(m[1]))['i'] in js[:4]:
            print('\n##',f,j['i'],'kind',j['kind'],'paused',j['paused'],'landed',(j['landed'] or 0)-j['t0'])
            for t in j['trace']:
                a,b=t.split(' ',1); ms=int(a)+j['clock']-j['t0']
                if ms>-1500: print('  ',ms,b[:110])
