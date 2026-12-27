import pyarrow.parquet as pq, soundfile as sf, numpy as np, io, json, os, collections
S='/tmp/claude-0/s/131226029589/scratchpad/speech/'
os.makedirs(S+'en',exist_ok=True); os.makedirs(S+'zh',exist_ok=True)
# English: whole chapters, four voices, each about 100 s, a breath of 0.5 s between utterances
ch=collections.defaultdict(list)
for b in pq.ParquetFile(S+'dev_clean.parquet').iter_batches(200):
    for r in b.to_pylist(): ch[r['id'].rsplit('-',1)[0]].append(r)
seen=set(); n=0
for c in sorted(ch):
    sp=c.split('-')[0]
    if sp in seen or n==5: continue
    rs=sorted(ch[c],key=lambda r:r['id']); snd=[]; words=[]; t=0
    for r in rs:
        x,sr=sf.read(io.BytesIO(r['audio']['bytes']),dtype='int16'); assert sr==16000
        tr=[w for w in r['words'] if w['word'].strip()]
        ref=r['transcript'].split()
        for i,w in enumerate(tr): words.append([w['word'] if w['word']!='<unk>' or len(ref)!=len(tr) else ref[i], t+w['start'],t+w['end']])
        snd+= [x,np.zeros(8000,'int16')]; t+=len(x)/16000+.5
        if t>100: break
    if t<90: continue
    seen.add(sp); n+=1
    snd.append(np.zeros(16000,'int16')); np.concatenate(snd).tofile(S+f'en/{c}.raw'); json.dump(words,open(S+f'en/{c}.json','w')); print(c,round(t),len(words))
f=pq.ParquetFile(S+'aishell.parquet'); print(f.schema_arrow.names, f.metadata.num_rows)
r=next(f.iter_batches(2)).to_pylist()[1]; print({k:(v if not isinstance(v,dict) else {a:str(b)[:80] for a,b in v.items()}) for k,v in r.items()})
