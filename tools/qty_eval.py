import sys; sys.path.insert(0,'tools')
from qty_proto import *
import collections, pickle, os
MODE=os.environ.get('MODE','mean')
truth = {
 '_remote/shots/s1.png': [None,None,None,'4',None,None,'300','2','8','76'],
 '_remote/shots/s2.png': [None,None,'3',None,None,'4',None,None,'300','2','8','76'],
 '_remote/shots/s3.png': [None,'4','100','3','3',None,'26','2'],
 '_remote/last-frame.png': [None,'26','100',None,'2',None,'6','8','100'],
 '_remote/more/trade-latest.png': [None,None,'26',None,'2','100',None,'106'],
 '_remote/more/live.png': [None,None,None,'7','6','6','8',None,'200',None],
 '_remote/more/client-now.png': [None,'26','100',None,'2',None,'6','8','100'],
 '_remote/more/monitor-now.png': [None,'26','100',None,'2',None,'6','8','100'],
}
# header digits: (path, line index, digits string in order of the number glyphs inside parentheses)
samples=[]; cache={}; negatives=[]
for path,tr in truth.items():
    a=np.asarray(Image.open(path).convert('RGB')); rs=lines_of(path); cache[path]=(a,rs)
    if tr is None: continue
    for r,t in zip(rs,tr):
        gl,v=glyphs(a,r); q=qty_glyphs(gl)
        got=None if q is None else len(q[1])
        if (t is None)!=(q is None) or (t and len(t)!=got):
            print('SEG FAIL',path,r,t,got)
            if q is not None: negatives.append(q)
            continue
        if q:
            samples.append(('x',path,norm(q[0][4])))
            for ch,g in zip(t,q[1]): samples.append((ch,path,norm(g[4])))
print(collections.Counter(s[0] for s in samples))
def ncc(a,b):
    a=a-a.mean(); b=b-b.mean(); return (a*b).sum()/np.sqrt((a*a).sum()*(b*b).sum()+1e-9)
paths=sorted(set(s[1] for s in samples)); errs=0; tot=0
for hold in paths:
    tr=[s for s in samples if s[1]!=hold]; te=[s for s in samples if s[1]==hold]
    T={}
    for lab in set(s[0] for s in tr): T[lab]=np.mean([s[2] for s in tr if s[0]==lab],axis=0)
    for lab,_,g in te:
        if lab not in T: continue
        if MODE=='knn': sc=sorted(((ncc(g,s[2]),s[0]) for s in tr),reverse=True)
        else: sc=sorted(((ncc(g,t),l) for l,t in T.items()),reverse=True)
        tot+=1
        if sc[0][1]!=lab: errs+=1; print('ERR',hold,lab,'->',sc[:2])
print('LOO errors',errs,'/',tot)
T={lab:np.mean([s[2] for s in samples if s[0]==lab],axis=0) for lab in set(s[0] for s in samples)}
pickle.dump(T,open('/tmp/qty_T.pkl','wb'))
# margin report
for lab,_,g in samples:
    sc=sorted(((ncc(g,t),l) for l,t in T.items()),reverse=True)
    if sc[0][0]-sc[1][0]<0.1: print('low margin',lab,sc[:2])

# extra templates: 9 = real header sample + rotated 6; 5 = top of 6 + bottom of 3
a,rs=cache['_remote/shots/s1.png']; gl,v=glyphs(a,rs[1])
nine=norm(gl[11][4]); T['9']=(nine+T['6'][::-1,::-1])/2
five=np.vstack([T['6'][:5],T['3'][5:]]).copy(); T['5']=five
pickle.dump(T,open('/tmp/qty_T.pkl','wb'))
def classify(g):
    sc=sorted(((ncc(g,t),l) for l,t in T.items()),reverse=True); return sc
# negatives: lines without qty where segmentation found an x-pattern
for q in negatives:
    xs=classify(norm(q[0][4])); ds=[classify(norm(d[4]))[0] for d in q[1]]
    print('NEG x',xs[0], 'x-score',[s for s in xs if s[1]=='x'], 'digits',ds)
# min scores on positives
xmin=min(ncc(g,T['x']) for l,_,g in samples if l=='x'); dmin=min(classify(g)[0][0] for l,_,g in samples if l!='x')
print('min x score',xmin,'min digit score',dmin)
print('--- left col rows 3..5 / middle bar left cells')
for lab in '3860':
    print(lab, [ (round(g[3:6,0].mean(),2), round(g[4,:2].mean(),2)) for l,_,g in samples if l==lab])
print('T5', round(T['5'][3:6,0].mean(),2), 'T9', round(T['9'][3:6,0].mean(),2))
print('--- normalized features: left3-6, left5, right1-3')
def feats(g):
    g=g/max(g.max(),1e-6); return (round(g[3:6,0].mean(),2), round(g[5,0],2), round(g[1:3,-1].mean(),2))
for lab in '3865':
    print(lab, [feats(g) for l,_,g in samples if l==lab])
for path,i in [('_remote/more/client-now.png',6),('_remote/more/live.png',4),('_remote/more/live.png',6)]:
    a,rs=cache[path]; gl,v=glyphs(a,rs[i]); q=qty_glyphs(gl); print(path,i,feats(norm(q[1][0][4])))
print('T5',feats(T['5']),'T9',feats(T['9']))
# export kNN sample bank (deduped) + synthetic 5 and 9
bank=[]
for lab,_,g in samples:
    if any(l==lab and ncc(g,h)>0.99 for l,h in bank): continue
    bank.append((lab,g))
bank.append(('9',T['9'])); bank.append(('5',T['5']))
print('bank',len(bank),collections.Counter(l for l,_ in bank))
lines=[]
for lab,g in sorted(bank,key=lambda b:b[0]):
    v=np.clip(np.round(g*255),0,255).astype(int).flatten()
    lines.append("    ('%s', [%s]),"%(lab, ', '.join(str(x) for x in v)))
open('/tmp/bank.rs','w').write('\n'.join(lines))
