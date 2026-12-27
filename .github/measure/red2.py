import subprocess,json,time,os,shutil,sys
V='/tmp/claude-0/s/347666315134/scratchpad/vm'; R='/tmp/claude-0/s/347666315134/scratchpad/red'
rev=subprocess.check_output(['git','-C',V,'rev-parse','HEAD'],text=True).strip()
shutil.rmtree(R,ignore_errors=True); os.makedirs(R)
subprocess.run(f"git -C {V} archive HEAD | tar -x -C {R}",shell=True,check=True)
gone=0
for f in subprocess.check_output(['git','-C',V,'ls-files'],text=True).splitlines():
    if f.endswith('.md') or f.split('/')[0] in('docs','proofs','.github') or (f.startswith('app/') and not f.endswith('Cargo.toml') and not f.startswith('app/agent/')):
        os.path.lexists(f'{R}/{f}') and os.remove(f'{R}/{f}'); gone+=1
print(gone,'files left out',flush=True)
A='c: { test = c.drvPath; driver = c.driver.outPath; }'
def ev(ref,n):
    a=time.time(); p=subprocess.run(['nix','eval','--json','--no-write-lock-file',f'{ref}#checks.x86_64-linux.{n}','--apply',A],capture_output=True,text=True)
    if p.returncode: return None,time.time()-a,[l for l in p.stderr.splitlines() if 'error:' in l][-2:]
    return json.loads(p.stdout),time.time()-a,''
for n in sys.argv[1:]:
    r=ev(f'path:{R}',n); f=ev(f'git+file://{V}?shallow=1&rev={rev}',n) if not r[2] else (None,0,'')
    print(n,'full %.0f s, reduced %.0f s'%(f[1],r[1]),'SAME' if f[0] and f[0]==r[0] else 'DIFFERENT',f[2],r[2],flush=True)
