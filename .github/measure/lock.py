import subprocess,hashlib,tomllib
g=lambda *a:subprocess.run(['git',*a],capture_output=True,text=True).stdout
cs=g('log','--first-parent','--since=2026-12-22','--format=%H %cI','origin/main').split('\n')[:-1][::-1]
prev=None; n=r=o=full=0
for l in cs:
    h,t=l.split()
    lock,toml=g('show',f'{h}:Cargo.lock'),g('show',f'{h}:Cargo.toml')
    a=hashlib.sha256((lock+toml).encode()).hexdigest()
    p=[(x['name'],x['version'],x['source'],x.get('checksum'),tuple(x.get('dependencies',[]))) for x in tomllib.loads(lock)['package'] if 'source' in x]
    d=tomllib.loads(toml); q=hashlib.sha256(repr((p,d.get('profile'),d.get('patch'))).encode()).hexdigest()
    if prev:
        n+=1; full+=a!=prev[0]; o+=q!=prev[1]
        if a!=prev[0] and t>'2026-12-26': print(t[5:16],h[:9],'lock/toml changed;','OUTSIDE crates or profiles too' if q!=prev[1] else 'only our own crates')
    prev=(a,q)
print(n,'merges;',full,'change the key;',o,'change an outside crate or a profile')
