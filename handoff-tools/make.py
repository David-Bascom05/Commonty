import os
S='/tmp/claude-0/s/831631675943/scratchpad/films/'
def st(t,sep=','): return f"{int(t//3600):02}:{int(t//60)%60:02}:{int(t%60):02}{sep}{int(t*1000)%1000:03}"
for l,w in (('eng','English line'),('deu','Deutsche Zeile')):
    open(S+l+'.srt','w').write(''.join(f"{i+1}\n{st(1+i*3)} --> {st(3.4+i*3)}\n{w} {i+1}\n\n" for i in range(38)))
