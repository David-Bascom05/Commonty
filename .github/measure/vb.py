import re,json,collections,os
from datetime import datetime as D
n={}
for r in ("51985617726","51980346926"):
    for j in json.load(open(f'v-{r}.json'))['jobs']: n[str(j['id'])]=(r,j['name'])
B=collections.defaultdict(collections.Counter); C=collections.defaultdict(dict); Dn=collections.defaultdict(dict)
for i,(r,name) in n.items():
    p=f'vl/{i}.log'
    if not os.path.exists(p): continue
    t=re.sub(r'\x1b\[[0-9;]*m','',open(p,errors='replace').read())
    ev=re.findall(r'evaluated in (\d+) s',t); bu=re.search(r' built in (\d+) s',t)
    d=set(re.findall(r"building '/nix/store/([a-z0-9]{32}-[^']+)\.drv'",t))
    for x in d: B[r][x]+=1
    fetched=re.search(r'will be fetched \(([\d.]+ \w+) download',t)
    print(r[-4:],name,'eval',ev,'built',bu and bu[1],'drvs',len(d),'fetch',fetched and fetched[1],'same' if 'machines are the same' in t else '')
for r in B:
    c=B[r]; print(r,'builds',sum(c.values()),'distinct',len(c)); print([(d[33:],k) for d,k in c.most_common(14)])
