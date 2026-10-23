import re,collections,bisect,sys
D='C:/Users/gasto/AppData/Local/Temp/claude/E--SimsPort/3fda2448-b8f6-4f56-97e6-0750083e4d3b/scratchpad/'
syms=[]
for l in open(D+'syms2.txt',encoding='utf-8',errors='replace'):
    p=l.rstrip('\n').split(' ',2)
    if len(p)==3 and p[1] in 'tT': syms.append((int(p[0],16)-0x140000000,p[2]))
syms.sort(); sa=[s[0] for s in syms]
ex=[]
for l in open(D+'ntdll_exports.txt'):
    p=l.strip().split()
    if len(p)==2: ex.append((int(p[1],16),p[0]))
ex.sort(); ea=[e[0] for e in ex]
gsyms={}
for l in open(r'E:/SimsPort/Castaway/config/R42P69/symbols.txt'):
    m=re.match(r'(\S+) = \.text:0x([0-9A-F]{8});',l)
    if m: gsyms[m.group(2)]=m.group(1)
def name(a):
    mod,off=a.rsplit('+',1); off=int(off,16)
    if mod=='CastawaysRecompiled.exe':
        i=bisect.bisect_right(sa,off)-1; n=syms[i][1]
        m=re.match(r'func_([0-9A-F]{8})',n)
        if m: n=n+' '+gsyms.get(m.group(1),'')[:70]
        return n
    if mod=='ntdll.dll':
        i=bisect.bisect_right(ea,off)-1; return 'ntdll!'+ex[i][1]
    return mod
txt=open(r'E:\SimsPort\wiicompiled\native-build\castaway_profile.txt').read()
minw=int(sys.argv[1]) if len(sys.argv)>1 else 10
use=[w for w in txt.split('=== WINDOW ')[1:] if int(w.split()[0])>=minw]
f=collections.Counter(); tot=0; cat=collections.Counter()
for w in use:
    for t in w.split('--- THREAD ')[1:]:
        hdr=t.splitlines()[0]
        if ' game' not in hdr: continue
        tot+=int(re.search(r'samples=(\d+)',hdr).group(1))
        for l in t.splitlines()[1:]:
            c,a=l.split(' ',1); n=name(a); c=int(c); f[n]+=c
            if n.startswith('func_'): cat['translated game code']+=c
            elif re.match(r'ntdll!(Zw|Nt)(Wait|Delay)|ntdll!RtlSleepCond',n): cat['waiting']+=c
            elif n.startswith('win32u'): cat['win32u']+=c
            elif re.search(r'GX|gx|aurora|Aurora|HleFifo|DisplayList|Tex|Vtx',n): cat['GX/Aurora HLE']+=c
            elif re.search(r'Invoke|Dispatch|Thunk|ppc|Ppc|PPC',n): cat['dispatch/ABI glue']+=c
            else: cat['other']+=c
print('game thread samples',tot)
for k,v in cat.most_common(): print(f'  {100*v/tot:5.1f}% {k}')
print('--- top functions:')
for n,c in f.most_common(int(sys.argv[2]) if len(sys.argv)>2 else 30): print(f'{100*c/tot:5.2f}% {n[:120]}')
