import os,sys,collections
t=sys.argv[1]; by=collections.Counter(); n=collections.Counter(); seen=set()
for root,ds,fs in os.walk(t):
    for f in fs:
        p=os.path.join(root,f)
        try: st=os.lstat(p)
        except OSError: continue
        if st.st_ino in seen: continue
        seen.add(st.st_ino)
        e=os.path.splitext(f)[1]
        k = 'incremental' if '/incremental/' in p else (e or ('exe' if st.st_mode&0o111 and st.st_size>1e5 else 'noext'))
        if k=='exe' and st.st_nlink>1: k='exe-linked'
        if k=='exe' and 'build_script' in f or 'build-script' in f: k='build-script'
        by[k]+=st.st_size;n[k]+=1
for k,v in by.most_common(12): print(f"{k:14} {v/1e9:7.2f} GB {n[k]}")
