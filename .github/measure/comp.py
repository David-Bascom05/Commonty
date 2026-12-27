import re,sys,datetime as D
T=lambda s:D.datetime.fromisoformat(s[:26]).timestamp()
for f in sys.argv[1:]:
    L=[l.rstrip() for l in open(f,errors='replace')]; print('==',f)
    prev=None; t0=None
    for l in L:
        l=l.lstrip('\ufeff')
        m=re.match(r'(\S+?)Z (.*)',l)
        if not m: continue
        t=T(m[1]); s=re.sub(r'\x1b\[[0-9;]*m','',m[2])
        if s.startswith('##[group]Run'): t0=t; print(f'-- {s[12:90]}'); prev=None
        c=re.search(r'(Compiling|Finished|Checking|Running|Executable)\b.*',s)
        if c and t0:
            if prev and t-prev[0]>15: print(f'   +{prev[0]-t0:5.0f}s  gap {t-prev[0]:4.0f}s after: {prev[1][:70]}  | next {c[0][:60]}')
            prev=(t,c[0])
