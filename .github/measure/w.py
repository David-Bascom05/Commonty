import json,glob,datetime as D
P=lambda s: D.datetime.fromisoformat(s.replace('Z','+00:00')).timestamp() if s else None
runs={}
for l in open('runs.tsv'):
    f=l.rstrip('\n').split('\t'); runs[int(f[0])]=(f[1].split()[0]+(' '+f[1].split()[1] if f[1].startswith('check') else ''),f[3])
J=[]
for f in glob.glob('j-*.json'):
    for j in json.load(open(f)).get('jobs',[]):
        if not j.get('runner_name') and j['status']!='queued': continue
        J.append((P(j['created_at']),P(j['started_at']),P(j.get('completed_at')) or 9e12,j['name'],runs[j['run_id']],j['run_id'],j['conclusion'],(j.get('labels') or ['?'])[0]))
if __name__=='__main__':
    T=lambda t:D.datetime.utcfromtimestamp(t).strftime('%H:%M:%S')
    rows=[]
    for c,s,e,n,r,i,k,l in J:
        if n.endswith('-required') and s and s-c>20: rows.append((s-c,c,s,n,r,i))
    print(sum(n.endswith('-required') for _,_,_,n,*_ in J),'gate jobs;',len(rows),'waited over 20 s')
    for w,c,s,n,r,i in sorted(rows,reverse=True)[:14]:
        held={}
        m=(c+s)/2
        for a,b,z,nn,rr,ii,k,l in J:
            if b and b<=m<z: held[f'{rr[0]} {ii}']=held.get(f'{rr[0]} {ii}',0)+1
        print(f'{w:5.0f} s {T(c)}-{T(s)} {n} {r[1]} {i}: {sum(held.values())} running:',', '.join(f'{v} {k}' for k,v in sorted(held.items(),key=lambda x:-x[1])))
