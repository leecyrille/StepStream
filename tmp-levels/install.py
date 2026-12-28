"""Renames every sixth level to "Expert+ N" and appends the new levels. Notes of existing levels stay byte for byte. usage: install.py PACK LEVELS [--write]"""
import sys,re,glob,os,hashlib
pack,lev=sys.argv[1:3]; write='--write' in sys.argv; n=0
notes=lambda t:[(re.search(rb'#DIFFICULTY:(.*?);',p)[1],re.search(rb'#METER:(.*?);',p)[1],hashlib.md5(re.search(rb'#NOTES:(.*?);',p,re.S)[1]).hexdigest()) for p in t.split(b'#NOTEDATA:')[1:]]
for f in sorted(glob.glob(os.path.join(pack,'*','*.ssc'))):
    old=open(f,'rb').read(); parts=old.split(b'#NOTEDATA:'); out=parts[:1]; did=[]
    for p in parts[1:]:
        if re.search(rb'#DIFFICULTY:Edit;',p) and b'Expert+' not in p:
            m=re.search(rb'#METER:(\d+);',p)[1]
            p,a=re.subn(rb'#CHARTNAME:.*?;',b'#CHARTNAME:Expert+;',p); p,b=re.subn(rb'#DESCRIPTION:.*?;',b'#DESCRIPTION:Expert+ '+m+b';',p); assert (a,b)==(1,1),(f,a,b); did.append(m)
        out.append(p)
    new=b'#NOTEDATA:'.join(out)
    a=os.path.join(lev,os.path.basename(f)[:-4]+'.level')
    if os.path.exists(a):
        add=open(a,'rb').read(); m=re.search(rb'#METER:(\d+);',add)[1]
        if b'#DESCRIPTION:Expert+ '+m+b';' not in new:
            if b'\r\n' in old: add=add.replace(b'\n',b'\r\n')
            new=new.rstrip()+(b'\r\n\r\n' if b'\r\n' in old else b'\n\n')+add; did.append(b'new '+m)
    assert notes(new)[:len(notes(old))]==notes(old),f
    print(os.path.basename(f),did,len(notes(new)),'levels'); n+=1
    if write and new!=old:
        os.makedirs(os.path.join(lev,'before'),exist_ok=True); open(os.path.join(lev,'before',os.path.basename(f)),'wb').write(old); open(f,'wb').write(new)
print(n,'songs','written' if write else 'dry run')
