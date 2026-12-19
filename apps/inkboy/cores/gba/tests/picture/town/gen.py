# A small town scene, 240 by 160 in the Advance's colours, as a C array.
import math
W,H=240,160
def rgb(r,g,b): return min(r,31)|min(g,31)<<5|min(b,31)<<10
F={'A':"010101111101101",'B':"110101110101110",'C':"011100100100011",'D':"110101101101110",'E':"111100110100111",
'F':"111100110100100",'G':"011100101101011",'H':"101101111101101",'I':"111010010010111",'J':"001001001101010",
'K':"101101110101101",'L':"100100100100111",'M':"101111111101101",'N':"110101101101101",'O':"010101101101010",
'P':"110101110100100",'Q':"010101101111011",'R':"110101110101101",'S':"011100010001110",'T':"111010010010010",
'U':"101101101101111",'V':"101101101101010",'W':"101101111111101",'X':"101101010101101",'Y':"101101010010010",
'Z':"111001010100111",'.':"000000000000010",'!':"010010010000010"}
f=[0]*(W*H)
def text(x,y,s,c,scale=1):
    for ch in s:
        g=F.get(ch)
        if g:
            for r in range(5):
                for b in range(3):
                    if g[r*3+b]=='1':
                        for dy in range(scale):
                            for dx in range(scale): f[(y+r*scale+dy)*W+x+b*scale+dx]=c
        x+=4*scale
for y in range(H):
    for x in range(W):
        if y<70: t=y*31//70; c=rgb(8+t//2,16+t//2,31)
        elif y<110:
            hill=90+12*math.sin(x/30)
            c=rgb(10,22,12) if y<hill else (rgb(12,26,8) if (x//8+y//8)%2==0 else rgb(14,28,10))
        else: c=rgb(26,22,14)
        f[y*W+x]=c
for y in range(H):
    for x in range(W):
        dx,dy=x-200,y-22
        if dx*dx+dy*dy<144: f[y*W+x]=rgb(31,30,12)
        for cx,cy in ((40,20),(110,34)):
            dx,dy=(x-cx)/2,y-cy
            if dx*dx+dy*dy<40: f[y*W+x]=rgb(31,31,31)
for tx in (30,70,150):
    for y in range(60,96):
        for x in range(tx,tx+20):
            dx,dy=x-tx-10,y-72; d=dx*dx+dy*dy
            if d<100: f[y*W+x]=rgb(2,6,3) if d>80 else (rgb(8,24,8) if dx+dy<0 else rgb(4,16,6))
            elif abs(dx)<3 and y>=82: f[y*W+x]=rgb(14,8,4)
# a house
for y in range(66,100):
    for x in range(176,216):
        e=x in(176,215) or y in(66,99)
        roof=y<78
        f[y*W+x]=rgb(3,3,4) if e else (rgb(24,8,6) if roof and (x+y)%4<2 else rgb(20,6,5) if roof else rgb(28,26,20))
for y in range(84,99):
    for x in range(190,200): f[y*W+x]=rgb(12,7,4) if not(x in(190,199) or y==84) else rgb(3,3,4)
for y in range(82,90):
    for x in range(203,211): f[y*W+x]=rgb(10,20,28) if not(x in(203,210) or y in(82,89)) else rgb(3,3,4)
for y in range(84,108):
    for x in range(112,126):
        e=x in(112,125) or y in(84,107)
        f[y*W+x]=rgb(2,2,3) if e else rgb(30,22,16) if y<91 else rgb(26,6,6) if y<100 else rgb(6,8,24)
for y in range(110,120):
    for x in range(W): f[y*W+x]=rgb(6,14,26) if (x+y*3)%12<6 else rgb(8,18,28)
for y in range(124,156):
    for x in range(8,232):
        e=x<10 or x>=230 or y<126 or y>=154
        f[y*W+x]=rgb(4,6,14) if e else rgb(30,30,28)
text(16,130,"PROF ELM VISITS THE TOWN TODAY.",rgb(6,6,8))
text(16,138,"YOUR RIVAL HAS LEFT. PLEASE HELP!",rgb(6,6,8))
text(16,147,"ASH",rgb(26,6,6)); text(36,147,"LEAF",rgb(6,18,6)); text(60,147,"LEVEL",rgb(6,8,26))
text(70,6,"INK TOWN",rgb(31,31,31),2)
open('scene.h','w').write("static const unsigned short scene[%d]={%s};\n"%(W*H,",".join(map(str,f))))
