import re,sys,glob,ast,statistics as st
for d in sys.argv[1:]:
    for f in glob.glob(d+'/*-readings.txt'):
        n=0; bad=[]; tail=[]
        for l in open(f):
            m=re.match(r"RAW (\d+) (\{.*?\})(?: copies (\[.*?\]\]|\[\]|None))? (-?\d+:.*)",l)
            if not m: continue
            n+=1; s=ast.literal_eval(m[2]); r=[x.split(':') for x in m[4].split()]
            w=[(int(a),b) for a,b in r if b[-1] in 'gkx']
            if w: bad.append((m[1],s.get('landed'),'copied',s.get('copied'),'gone',s.get('gone'),w[:5],m[3]))
        print(d.split('/')[-1],f.split('/')[-1][:-13],n,'jumps',len(bad),'with a wrong reading')
        for b in bad[:8]: print('   ',*b)
