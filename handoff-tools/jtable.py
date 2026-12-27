import re,glob,sys,statistics as st
S='/tmp/claude-0/s/831631675943/scratchpad/jt/'
for step in ('PlayerJumpTimes','PlayerJumpSeen'):
    print(step)
    for b in sys.argv[2:]:
        rows={}; k=0
        for f in sorted(glob.glob(f'{S}{sys.argv[1]}-{b}-*.log')):
            ls=open(f,errors='replace').read().split('\n'); at=[i for i,l in enumerate(ls) if l.startswith('walk: '+step+' (')]
            l=next((x for x in reversed(ls[:at[0]]) if 'near forward' in x),None) if at else None
            if not l: continue
            k+=1
            for n,v in re.findall(r'(near forward|near back|far forward|far after resting|far back) \d+ ms \(([\d ]+)\)',l): rows.setdefault(n,[]).append([int(x) for x in v.split()])
        print(f'  {b} ({k} runs)',' | '.join(f"{n} {st.median(sum(v,[])):.0f} [{min(sum(v,[]))}-{max(sum(v,[]))}] step medians {sorted(sorted(x)[len(x)>>1] for x in v)}" for n,v in rows.items()))
