import pyarrow.parquet as pq, numpy as np, io, json, soundfile as sf
S='/tmp/claude-0/s/131226029589/scratchpad/speech/'
rows=[r for b in pq.ParquetFile(S+'aishell.parquet').iter_batches(60) for r in b.to_pylist()][:0]
it=iter(r for b in pq.ParquetFile(S+'aishell.parquet').iter_batches(60) for r in b.to_pylist())
for n in range(5):
    snd=[];words=[];t=0
    while t<100:
        r=next(it); x,sr=sf.read(io.BytesIO(r['context']['bytes']),dtype='int16'); assert sr==16000
        e=np.array([np.sqrt(np.mean(x[i:i+160].astype(float)**2)) for i in range(0,len(x)-160,160)])
        on=e>max(e.max()*.03,np.percentile(e,10)*2.5); idx=np.flatnonzero(on)
        # characters are spread evenly over the voiced 10 ms, pauses over 0.15 s left out
        v=on.copy(); g=0
        a,b=idx[0],idx[-1]; run=a
        for i in range(a,b+1):
            if on[i]:
                if i-run<=15: v[run:i]=True
                run=i
        vi=np.flatnonzero(v[:b+1]); cs=[c for c in r['answer'] if not c.isspace()]
        for k,c in enumerate(cs):
            words.append([c,t+vi[int(k*len(vi)/len(cs))]/100,t+vi[min(len(vi)-1,int((k+1)*len(vi)/len(cs)))]/100])
        snd+=[x,np.zeros(8000,'int16')]; t+=len(x)/16000+.5
    snd.append(np.zeros(16000,'int16')); np.concatenate(snd).tofile(S+f'zh/a{n}.raw'); json.dump(words,open(S+f'zh/a{n}.json','w')); print(n,round(t),len(words))
