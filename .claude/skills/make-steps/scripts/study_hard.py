"""Compares official charts rated 11 to 13 with the 8s to 10s: speed bands, run lengths, jumps and holds inside runs, movement. Prints totals only.

Runs where the official step files are, next to rated.jsonl (one line per chart: path, diff, r = the game's rating). The result is in reference/hard.md."""
import json,sys,statistics as st
from collections import Counter,defaultdict
sys.path.insert(0,'scripts')
from simfile import read,feet
G=defaultdict(dict)
for l in open('rated.jsonl',encoding='utf-8'):
    d=json.loads(l)
    if d['r']>=7.5: G[d['path']][d['diff']]=d['r']
B=[('8-9',8,9),('9-10',9,10),('10-11',10,11),('11-12',11,12),('12-14',12,14)]
F=defaultdict(lambda:defaultdict(list)); SRC=defaultdict(Counter); pairs=[]
q=lambda v,p:sorted(v)[min(len(v)-1,int(p*len(v)))]
def sub(b):
    f=b%1
    for n,s in ((1,'4'),(2,'8'),(4,'16'),(3,'12'),(6,'24'),(8,'32')):
        if abs(f*n-round(f*n))<.02: return s
    return 'finer'
def feat(rows):
    n=len(rows);T=[r[0] for r in rows];P=[r[2] for r in rows];bt=[r[1] for r in rows];g=[b-a for a,b in zip(T,T[1:])];o={}
    dur=T[-1]-T[0]; J=[len(p)>1 for p in P]
    c=Counter(sub(b) for b in bt)
    for s in('12','24','32','finer'): o['% rows on '+s]=100*c[s]/n
    for w in(4,12,30):
        x=[sum(a<=t<a+w for t in T)/w for a in range(int(T[0]),max(int(T[0])+1,int(T[-1])-w+1))]; o[f'best {w} s, steps/s']=max(x)
        if w==12: o['best 12 s / mean']=max(x)/(n/dur); k=max(range(len(x)),key=lambda i:x[i]); o['where the best 12 s is, %']=100*(k+6)/dur
        if w==4: o['% of time over 8/s']=100*sum(v>=8 for v in x)/len(x); o['% of time under 4/s']=100*sum(v<4 for v in x)/len(x)
    o['rests over 1 s per min']=60*sum(v>1 for v in g)/dur; o['rests .45-1 s per min']=60*sum(.45<v<=1 for v in g)/dur
    # speed bands, % of gaps
    for a,z in((0,.06),(.06,.085),(.085,.105),(.105,.125),(.125,.16),(.16,.23),(.23,.5)): o[f'% gaps {a}-{z}']=100*sum(a<v<=z for v in g)/len(g)
    # runs under .135
    def runs(lim):
        i=0;r=[]
        while i<n-1:
            k=i
            while k<n-1 and g[k]<=lim: k+=1
            if k>i: r.append((i,k-i+1))
            i=max(k,i)+1 if k==i else k
        return r
    R=runs(.135); m=dur/60
    for a,z in((2,2),(3,3),(4,4),(5,8),(9,16),(17,32),(33,999)): o[f'runs <.135 of {a}-{z} per min']=sum(a<=x<=z for _,x in R)/m
    R1=runs(.095); 
    for a,z in((2,2),(3,3),(4,5),(6,9),(10,999)): o[f'runs <.095 of {a}-{z} per min']=sum(a<=x<=z for _,x in R1)/m
    # jumps
    j=[i for i in range(1,n-1) if J[i]]; o['jumps per min']=len(j)/m; o['hands']=sum(len(p)>2 for p in P)
    ins=[i for i in j if g[i-1]<=.225 and g[i]<=.225]; vin=[i for i in j if g[i-1]<=.14 and g[i]<=.14]; o['jumps in runs <.225 per min']=len(ins)/m; o['jumps in runs <.14 per min']=len(vin)/m
    o['% jumps, step before <.14']=100*sum(g[i-1]<=.14 for i in j)/max(1,len(j)); o['% jumps, step before .14-.225']=100*sum(.14<g[i-1]<=.225 for i in j)/max(1,len(j)); o['% jumps, step after <.14']=100*sum(g[i]<=.14 for i in j)/max(1,len(j)); o['% jumps, step after .14-.225']=100*sum(.14<g[i]<=.225 for i in j)/max(1,len(j))
    if len(ins)>3:
        o['in-run jump: shares arrow with step before %']=100*sum(bool(set(P[i])&set(P[i-1])) for i in ins)/len(ins); o['in-run jump: shares arrow with step after %']=100*sum(bool(set(P[i])&set(P[i+1])) for i in ins)/len(ins)
        d=[sum(1 for _ in range(a,b)) for a,b in zip(ins,ins[1:]) if T[b]-T[a]<1.2]; 
        if len(d)>3:
            for s in(1,2,3,4): o[f'in-run jumps {s} rows apart %']=100*sum(x==s for x in d)/len(d)
        o['in-run jump on a beat %']=100*sum(sub(bt[i])=='4' for i in ins)/len(ins)
    jj=[i for i in range(1,n) if J[i] and J[i-1]]; o['jump straight after a jump, per min']=len(jj)/m; o['of those, <.3 s %']=100*sum(g[i-1]<.3 for i in jj)/max(1,len(jj))
    # holds
    H=[(i,a,e) for i,r in enumerate(rows) for a,e in r[3].items()]; o['holds per min']=len(H)/m
    hs=[sum(T[i]<t<e[1]-.02 for t in T[i+1:i+40]) for i,_,e in H]; o['holds with steps during, per min']=sum(x>0 for x in hs)/m; o['most steps during a hold']=max(hs,default=0)
    fs=[1 for i,_,e in H for k in range(i+1,min(n,i+40)) if T[k]<e[1]-.02 and g[k-1]<.225]; o['fast steps under a hold, per min']=len(fs)/m
    # movement in fast runs
    W=[P[i:i+4] for i in range(n-3) if not any(J[i:i+4]) and max(g[i:i+3])<=.225]; 
    if len(W)>20:
        o['run4: rocking ABAB %']=100*sum(x[0]==x[2]!=x[1]==x[3] for x in W)/len(W); o['run4: all four %']=100*sum(len(set(x))==4 for x in W)/len(W); o['run4: three arrows %']=100*sum(len(set(x))==3 for x in W)/len(W)
        o['run4: starts ABA (trill) %']=100*sum(x[0]==x[2] for x in W)/len(W)
    Ft=feet(rows); c=Counter(); 
    for i in range(1,n):
        e=Ft[i][1]
        if e: c[e,'<.14' if g[i-1]<.14 else '.14-.225' if g[i-1]<=.225 else '.225+']+=1
    for k in(('crossover','<.14'),('crossover','.14-.225'),('crossover','.225+'),('jack','<.14'),('jack','.14-.225'),('jack','.225+'),('double','<.14'),('double','.14-.225'),('switch','.14-.225')): o[f'{k[0]} {k[1]} per min']=c[k]/m
    jk=[i for i in range(1,n) if P[i]==P[i-1] and g[i-1]<.35]; o['same arrow within .35 s per min']=len(jk)/m; o['same arrow within .225 s per min']=sum(g[i-1]<.225 for i in jk)/m
    # rhythm changes inside a bar
    bars=defaultdict(list)
    for r in rows: bars[int(r[1]//4)].append(r)
    mix=0
    for b in bars.values():
        s={sub(r[1]) for r in b}; mix+=len([1 for x in('12','24','32') if x in s])>0
    o['% bars with 12ths, 24ths or 32nds']=100*mix/len(bars); o['length s']=dur
    full=sum(len(b)>=15 for b in bars.values()); o['% bars with 15+ rows']=100*full/len(bars); o['% bars under 6 rows']=100*sum(len(b)<6 for b in bars.values())/len(bars)
    gg=[x for x in g if x>0]; o['16th speed']=0
    return o
for path,D in G.items():
    ch={c.name:c for c in read(path)}; fam='ITG' if 'Groove' in path else 'DDR'
    for d,r in D.items():
        if d not in ch: continue
        b=next((n for n,a,z in B if a<=r<z),None)
        if not b: continue
        for k,v in feat(ch[d].rows).items(): F[b][k].append(v)
        SRC[b][fam]+=1
    hi=[d for d,r in D.items() if r>=11 and d in ch]; lo=[d for d,r in D.items() if 8.5<=r<10.3 and d in ch]
    for h in hi:
        for l in lo:
            A={round(x[1]*48):x[2] for x in ch[h].rows}; Z={round(x[1]*48):x[2] for x in ch[l].rows}; same=set(A)&set(Z); new=set(A)-set(Z); pairs.append(dict(keep=100*len(same)/len(Z),samearrows=100*sum(A[x]==Z[x] for x in same)/len(same),more=len(A)/len(Z),new8=100*sum(x%48==24 for x in new)/max(1,len(new)),new4=100*sum(x%48==0 for x in new)/max(1,len(new)),new16=100*sum(x%24==12 for x in new)/max(1,len(new)),newfine=100*sum(x%12!=0 for x in new)/max(1,len(new)),jumpsadded=sum(len(v)>1 for v in A.values())-sum(len(v)>1 for v in Z.values())))
print({b:dict(c) for b,c in SRC.items()})
for k in F['9-10']: print(f'{k:46}',' | '.join('%5.1f (%.1f-%.1f)'%tuple(q(F[b][k],p) for p in(.5,.25,.75)) if F[b][k] else '-' for b,_,_ in B))
print('pairs',len(pairs)); 
for k in pairs[0]: print(k,['%.1f'%q([p[k] for p in pairs],x) for x in(.25,.5,.75)])
