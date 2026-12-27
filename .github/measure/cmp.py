import sys,subprocess,types; sys.path.insert(0,'.github')
import changes,units
old=types.ModuleType('old'); old.__dict__['__file__']='.github/changes.py'; exec(subprocess.check_output(['git','show','HEAD:.github/changes.py'],text=True),old.__dict__)
o,_,_=old.boxes(); n,r,_=changes.boxes(); print(len(o),len(n),'new:',sorted(n-o),'lost:',sorted(o-n))
fs=subprocess.check_output(['git','ls-files'],text=True).splitlines(); print(len(changes.unread(fs)),'of',len(fs),'unread')
