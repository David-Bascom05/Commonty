# every VM test in the tree without what changes.py takes for unread, and in the whole one, each evaluation's peak memory
import sys,json,importlib.util,time,os,subprocess,shutil; sys.dont_write_bytecode=True
s=importlib.util.spec_from_file_location('v','.github/vm-plan.py'); v=importlib.util.module_from_spec(s); s.loader.exec_module(v); changes=v.changes
F=changes.tests(); names=sys.argv[1:] or [n for n in F if not n.startswith("ci-vm-windows")]
to='/tmp/claude-0/s/347666315134/scratchpad/red'; shutil.rmtree(to,ignore_errors=True)
ask="c: { test = c.drvPath; driver = c.driver.outPath; }"; peak={}; secs={}
def ev(ref):
    def one(n):
        a=time.time(); p=subprocess.Popen(['nix','eval','--json','--no-write-lock-file',f'{ref}#checks.x86_64-linux.{n}','--apply',ask],stdout=subprocess.PIPE,stderr=open(f'/dev/shm/err-{n}','w'),text=True)
        out=p.stdout.read(); _,st,ru=os.wait4(p.pid,0); p.returncode=st
        if st: raise RuntimeError(f"status {st}: "+open(f'/dev/shm/err-{n}').read()[-600:])
        peak[n]=max(peak.get(n,0),ru.ru_maxrss/1e6); secs[n]=time.time()-a; return json.loads(out)
    return one
need={n:v.size(F[n]) for n in names}; ref=v.read_alone(os.getcwd(),to)
for tag,r in (('without the unread',ref),('whole',v.flake())):
    a=time.time(); got=v.side_by_side(need,ev(r)); print(tag,len(got),'in %.0f s'%(time.time()-a),'; most memory:',[(n,round(peak[n],1),round(secs[n])) for n in sorted(peak,key=lambda n:-peak[n])[:9]],flush=True)
    if tag=='whole': print('same:',sum(first[n]==got[n] for n in names),'different:',[n for n in names if first[n]!=got[n]])
    first=got
