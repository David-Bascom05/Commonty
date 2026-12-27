import re,sys,datetime as D
T=lambda s:D.datetime.fromisoformat(s[:26]).timestamp()
L=[l.lstrip('\ufeff').rstrip() for l in open(sys.argv[1],errors='replace')]
cur=None;t0=0;prev=0;out={}
for l in L:
    m=re.match(r'(\S+?)Z (.*)',l)
    if not m: continue
    t=T(m[1]); s=re.sub(r'\x1b\[[0-9;]*m','',m[2])
    r=re.search(r'Running (.*?) \((.*)\)',s)
    if r: cur=re.split(r'[\\/]',r[2])[-1].rsplit('-',1)[0]; t0=prev=t; continue
    if cur in sys.argv[2:]:
        if re.match(r'test \S+ \.\.\. |running|test result|test .* has been',s): out.setdefault(cur,[]).append((t-t0,s[:110]))
for c,v in out.items():
    print('==',sys.argv[1],c,len(v)); p=0
    for t,s in v:
        if t-p>=3 or 'result' in s or 'has been' in s: print(f'  {t:5.0f} (+{t-p:3.0f}) {s}')
        p=t
