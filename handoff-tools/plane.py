import subprocess,sys,numpy as np
S='/tmp/claude-0/s/831631675943/scratchpad/'
def img(f): return np.frombuffer(subprocess.run(['ffmpeg','-v','error','-i',f,'-f','rawvideo','-pix_fmt','rgb24','-'],capture_output=True).stdout,np.uint8).reshape(900,1400,3).astype(float)
def frame(n):
    b=subprocess.run(['ffmpeg','-v','error','-i',S+'t.mp4','-an','-vf',f"select='eq(n,{n})'",'-vsync','0','-frames:v','1','-f','rawvideo','-pix_fmt','yuv420p','-'],capture_output=True).stdout
    a=np.frombuffer(b,np.uint8).astype(float); return a[:230400].reshape(360,640),a[230400:288000].reshape(180,320),a[288000:].reshape(180,320)
for k,n in ((1,97),(3,1187),(4,None),(5,521)):
    if n is None: continue
    im=img(f'{S}tm-green/h264.converted-{k}.png')[40:760,:1280]
    c=im.reshape(180,4,320,4,3).mean((1,3))   # one value a chroma sample
    Y,U,V=frame(n); y=Y.reshape(180,2,320,2).mean((1,3))
    # Cr from what is on the screen, given the right Y and U where red is not clipped: r = 1.1644(y-16)+1.7927(v-128)
    r,g=c[...,0],c[...,1]
    vr=(r-1.1644*(y-16))/1.7927+128; vg=(1.1644*(y-16)-0.2132*(U-128)-g)/0.5329+128
    v=np.where((r>3)&(r<252),vr,vg)
    print('picture',n)
    for row in list(range(0,60,6))+[90,170]:
        print(f'  row {row:3}: on screen',' '.join(f'{v[row,x]:4.0f}' for x in range(4,320,24)),'| right',' '.join(f'{V[row,x]:4.0f}' for x in range(4,320,48)))
    # which rows of the right plane, halved, are the left half of each row?
    for row in (4,20,30):
        L,R=v[row,:160],v[row,160:]
        def best(h,P,name):
            hs=P[:, ::P.shape[1]//160][:, :160]; e=np.abs(hs-h).mean(1); i=int(e.argmin()); return f'{name} row {i} off {e[i]:.1f}'
        print('  row',row,'left:',best(L,V,'V'),best(L,U,'U'),best(L,Y,'Y'),'| right:',best(R,V,'V'),best(R,U,'U'),best(R,Y,'Y'), '| whole row:',f"{np.abs(V-v[row]).mean(1).min():.1f}")
