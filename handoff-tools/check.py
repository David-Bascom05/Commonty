import sys,subprocess
sys.dont_write_bytecode=True; sys.path.insert(0,'tests/movies')
import jumps as J
S='/tmp/claude-0/s/831631675943/scratchpad/'
right=J.decoded(S+'t.mp4',S+'t.rgb')
# pictures of the film scaled as the window does, some of them spoilt
raw=subprocess.run(['ffmpeg','-v','error','-i',S+'t.mp4','-an','-vf',"select='not(mod(n,97))',scale=1280:720:in_color_matrix=bt709,format=bgr0",'-vsync','0','-f','rawvideo','-'],capture_output=True).stdout
L=1280*720*4
class P:
    def __init__(s,d): s.d=d
    def rgb(s,x,y): i=(int(y)*1280+int(x))*4; b,g,r=s.d[i:i+3]; return r,g,b
box=[0,0,1280,720]; tally={}
for k in range(len(raw)//L):
    d=raw[k*L:(k+1)*L]; n=k*97
    other=raw[((k+9)%(len(raw)//L))*L:][:L]
    half=1280*300*4
    cases={'whole':d,'green below':d[:half]+bytes([0,135,0,0])*((L-half)//4),'black':bytes(L),'another below':d[:half]+other[half:],
           'green tint':bytes(min(255,v+60) if i%4==1 else v for i,v in enumerate(d)) if k<4 else None}
    for c,x in cases.items():
        if x is None: continue
        m,w=J.read(P(x),box,(640,360),right); t=tally.setdefault(c,[0,0]); t[0]+=1; t[1]+=bool(w) or m!=n
for c,(a,b) in tally.items(): print(f'{c}: said wrong {b} of {a}')
