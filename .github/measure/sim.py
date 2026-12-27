import json,glob,heapq
from w import J
runs={}
for c,s,e,n,r,i,k,l in J:
    if r[0]=='vm' and n.startswith('vm (') and s and e<9e12: runs.setdefault(i,[]).append((c,s,e-s,n))
for i,js in runs.items():
    d=[x[2] for x in js]
    if len(d)<10: continue
    print(i,len(d),'jobs, machine minutes',round(sum(d)/60),'longest',round(max(d)/60,1),'real',round((max(x[1]+x[2] for x in js)-min(x[0] for x in js))/60,1),'min')
    for m in (16,15,12,10,8):
        h=[0]*m
        for x in sorted(js,key=lambda x:x[1]): t=heapq.heappop(h); heapq.heappush(h,t+x[2])
        print('   at once',m,'->',round(max(h)/60,1),'min')
