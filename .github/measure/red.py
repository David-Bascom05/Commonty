# full tree against a tree without what no box is made from: are the machines the same?
import subprocess,json,time,os,shutil
V='/tmp/claude-0/s/347666315134/scratchpad/vm'; R='/tmp/claude-0/s/347666315134/scratchpad/red'
rev=subprocess.check_output(['git','-C',V,'rev-parse','HEAD'],text=True).strip()
shutil.rmtree(R,ignore_errors=True); os.makedirs(R)
subprocess.run(f"git -C {V} archive HEAD | tar -x -C {R}",shell=True,check=True)
for d in ('docs','proofs','.github','app/web','app/tauri','app/isolation'): shutil.rmtree(f'{R}/{d}',ignore_errors=True)
subprocess.run(f"find {R} -name '*.md' -delete",shell=True)
A='c: { test = c.drvPath; driver = c.driver.outPath; }'
def ev(ref,n):
    a=time.time(); p=subprocess.run(['nix','eval','--json','--no-write-lock-file',f'{ref}#checks.x86_64-linux.{n}','--apply',A],capture_output=True,text=True)
    if p.returncode: return None,time.time()-a,p.stderr.strip().splitlines()[-6:]
    return json.loads(p.stdout),time.time()-a,''
for n in ('mail-vm','git-vm','access','storage-disks','releases-now','ci-vm','install','games-vm'):
    f=ev(f'git+file://{V}?shallow=1&rev={rev}',n); r=ev(f'path:{R}',n)
    print(n,'full %.0f s, reduced %.0f s'%(f[1],r[1]),'SAME' if f[0] and f[0]==r[0] else 'DIFFERENT',f[2],r[2],flush=True)
