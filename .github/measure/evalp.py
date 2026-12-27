# all VM tests evaluated by N processes side by side: seconds and memory
import sys,subprocess,json,time,resource,concurrent.futures.thread,concurrent.futures as cf,os
sys.path.insert(0,'/tmp/claude-0/s/347666315134/scratchpad/vm/.github'); sys.dont_write_bytecode=True
os.chdir('/tmp/claude-0/s/347666315134/scratchpad/vm')
import changes
N=int(sys.argv[1]); rev=sys.argv[2] if len(sys.argv)>2 else subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip()
T=changes.tests(); names=sorted((n for n in T if not n.startswith('ci-vm-windows') and n!=changes.IMAGE),key=lambda n:(T[n],n))
ref=f"git+file://{os.getcwd()}?shallow=1&rev={rev}#checks.x86_64-linux"
def go(some):
    a=time.time()
    q=' '.join(json.dumps(n) for n in some)
    ap='cs: builtins.listToAttrs (map (n: { name = n; value = let c = cs.${n}; in { test = c.drvPath; drv = c.driver.drvPath; driver = c.driver.outPath; container = c.config.containers != { }; }; }) [ '+q+' ])'
    p=subprocess.Popen(['nix','eval','--json','--no-write-lock-file',ref,'--apply',ap],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    out,err=p.communicate()
    if p.returncode: print(err[-1500:]); return {}
    print(f"{len(some)} tests in {time.time()-a:.0f} s: {some[0]}..{some[-1]}",flush=True); return json.loads(out)
a=time.time(); k=-(-len(names)//N); parts=[names[i:i+k] for i in range(0,len(names),k)]
with cf.ThreadPoolExecutor(N) as ex: r={k:v for d in ex.map(go,parts) for k,v in d.items()}
print(len(r),'tests of',len(names),f"{time.time()-a:.0f} s, biggest process {resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss/1e6:.1f} GB")
json.dump(r,open(f'../q/evall-{rev[:8]}.json','w'))
