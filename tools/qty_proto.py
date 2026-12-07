import re, subprocess, sys, json
import numpy as np
from PIL import Image

def lines_of(path):
    out = subprocess.run(['cargo','run','-q','--example','dbg_lists','--',path],capture_output=True,text=True).stdout
    rs=[]
    for m in re.finditer(r'Rect \{ x: (\d+), y: (\d+), w: (\d+), h: (\d+) \} qty', out):
        rs.append(tuple(map(int,m.groups())))
    return rs

def glyphs(a, r):
    x,y,w,h = r
    c = a[max(0,y-1):y+h+1, max(0,x-1):x+w+1].astype(float)
    R,G,B = c[...,0],c[...,1],c[...,2]
    lu = (R*3+G*6+B)/10
    ch = c.max(2)-c.min(2)
    red = R-(G+B)/2
    bg = np.median(lu)
    v = np.clip((lu-bg-18)/55,0,1)
    v[(ch>=44)|(red>=28)] = 0
    col = v.sum(0)
    ink = col > COLT
    gl=[]; i=0; W=len(col)
    while i<W:
        if not ink[i]: i+=1; continue
        j=i
        while j<W and ink[j]: j+=1
        sub=v[:,i:j]; rows=np.where(sub.max(1)>0.3)[0]
        if len(rows): gl.append((i,j,rows[0],rows[-1]+1,sub[rows[0]:rows[-1]+1]))
        i=j
    return gl, v

def words(gl):
    ws=[]; 
    for g in gl:
        if ws and g[0]-ws[-1][-1][1] <= 2: ws[-1].append(g)
        else: ws.append([g])
    return ws

COLT=0.25
GW,GH=6,9
def norm(sub):
    h,w=sub.shape; out=np.zeros((GH,GW))
    for i in range(GH):
        y0=i*h/GH; y1=(i+1)*h/GH
        for j in range(GW):
            x0=j*w/GW; x1=(j+1)*w/GW
            s=0.0; a=0.0
            for yy in range(int(y0), min(h, int(np.ceil(y1)))):
                cy=min(y1,yy+1)-max(y0,yy)
                if cy<=0: continue
                for xx in range(int(x0), min(w, int(np.ceil(x1)))):
                    cx=min(x1,xx+1)-max(x0,xx)
                    if cx<=0: continue
                    s+=sub[yy,xx]*cx*cy; a+=cx*cy
            out[i,j]=s/a if a>0 else 0
    return out

def qty_glyphs(gl):
    """Return (xglyph, digit glyphs) for the trailing 'x N' or None."""
    gl=[g for g in gl if (g[3]-g[2])>=4 or (g[1]-g[0])>=3]
    if not gl: return None
    hs=sorted(g[3]-g[2] for g in gl); 
    for k in range(len(gl)-1,-1,-1):
        g=gl[k]; gh=g[3]-g[2]; gw=g[1]-g[0]
        tail=gl[k+1:]
        if not tail: continue
        th=max(t[3]-t[2] for t in tail)
        if all((t[3]-t[2])>=th*0.8 for t in tail) and gh<=th*0.8 and gh>=th*0.5 and 3<=gw<=th and abs(g[3]-max(t[3] for t in tail))<=1 and tail[0][0]-g[1]>=2:
            return g, tail
        if gh < th*0.8: return None
    return None
