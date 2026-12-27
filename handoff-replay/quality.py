# COMET-22 of each policy's final lines against the same translator's work on the whole line
# (kept in <dir>/ref.json), with a paired bootstrap against the first file named
import json,sys,numpy as np,warnings,logging
warnings.filterwarnings('ignore'); logging.disable(logging.WARNING)
S='/tmp/claude-0/s/131226029589/scratchpad/'
from comet import load_from_checkpoint
d=sys.argv[1]; ref=json.load(open(f"{S}speech/{d}/ref.json"))
m=load_from_checkpoint(S+'comet/ck/checkpoints/model.ckpt')
base=None
for f in sys.argv[2:]:
    rows=[]
    for r in json.load(open(S+'speech/'+f)):
        last={}
        for t,l,s,o,h in r['finals']: last[l]=(h,s)
        rows+=[{'src':h,'mt':s,'ref':ref[h]} for h,s in last.values()]
    x=np.array(m.predict(rows,batch_size=8,gpus=0,progress_bar=False,num_workers=1).scores)*100
    if base is None: base=x
    g=np.random.default_rng(1); D=x-base; b=[D[g.integers(0,len(D),len(D))].mean() for _ in range(2000)]
    print(f"{f:28s} COMET {x.mean():.1f}  against the first {D.mean():+.1f} ({np.percentile(b,2.5):+.1f} to {np.percentile(b,97.5):+.1f}), {len(x)} lines",flush=True)
