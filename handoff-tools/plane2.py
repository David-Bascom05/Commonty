import subprocess,sys,re,numpy as np
S='/tmp/claude-0/s/831631675943/scratchpad/'
img=lambda f: np.frombuffer(subprocess.run(['ffmpeg','-v','error','-i',f,'-f','rawvideo','-pix_fmt','rgb24','-'],capture_output=True).stdout,np.uint8).reshape(900,1400,3).astype(float)
for k in (1,2,3,4,5):
    im=img(f'{S}tm-green/h264.converted-{k}.png')[40:760,:1280].reshape(180,4,320,4,3).mean((1,3))
    R,G,B=im[...,0],im[...,1],im[...,2]
    # limited range 709 and 601: solve
    for name,(a,b,c,d) in {'709':(1.793,0.213,0.533,2.112),'601':(1.596,0.392,0.813,2.017)}.items():
        M=np.array([[1.164,0,a],[1.164,-b,-c],[1.164,d,0]]); inv=np.linalg.inv(M)
        yuv=np.stack([R,G,B],-1)@inv.T; Y=yuv[...,0]+16;U=yuv[...,1]+128;V=yuv[...,2]+128
        clip=((im<2)|(im>253)).any(-1)
        print(k,name,'unclipped',(~clip).mean().round(2),'V rows:',[int(np.median(V[r][~clip[r]])) if (~clip[r]).any() else None for r in range(0,180,12)], 'U:',[int(np.median(U[r][~clip[r]])) if (~clip[r]).any() else None for r in range(0,180,24)])
    np.save(S+f'v{k}.npy',np.stack([R,G,B],-1))
