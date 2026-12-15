"""Texture pass for avenue.py. Run with Python 3, Pillow, numpy, scipy and IPAex Gothic."""
from pathlib import Path
from math import cos, sin, pi
import random
import numpy as np
from scipy import ndimage as nd
from PIL import Image, ImageDraw, ImageFont, ImageFilter

out = Path(__file__).resolve().parents[2] / 'target/bevy_art/avenue'
out.mkdir(parents=True, exist_ok=True)
rng = np.random.default_rng(118)
random.seed(169)
U, pick = random.uniform, random.choice
TAU = 2*pi


def rgb(hexcode):
    return np.frombuffer(bytes.fromhex(hexcode), np.uint8).astype(float)


def tint(c, value):
    return tuple(np.clip(np.array(c)*value, 0, 255).astype(int))


def save(path, pixels):
    Image.fromarray(np.clip(pixels, 0, 255).astype(np.uint8)).save(out/(path+'.png'))


def dilate(name, canvas):
    # Carry petal colors outside the cutout to keep minified edges free of black fringes.
    data = np.array(canvas)
    i, j = nd.distance_transform_edt(data[:,:,3] == 0, return_indices=True, return_distances=False)
    data[:,:,:3] = data[i,j,:3]
    save(name, data)


def normal(path, h, strength):
    dx = (np.roll(h, -1, 1)-np.roll(h, 1, 1))*strength
    dy = (np.roll(h, -1, 0)-np.roll(h, 1, 0))*strength
    nz = 127.0/np.sqrt(1+dx*dx+dy*dy)
    save(path+'_n', np.dstack((128-dx*nz, 128+dy*nz, 128+nz)))


def noise(x, y=None, scale=1024, order=3):
    return nd.zoom(rng.standard_normal((y or x,x), dtype=np.float32), (scale/(y or x),scale/x),order=order,mode='grid-wrap',grid_mode=True)


def surfaces():
    grain = noise(1024)
    dust = noise(560, order=1)
    grit = noise(315)
    bumps = (np.maximum(0,grit-.58)*.66 + np.maximum(0,dust-.84)*.85 + grain*.25 - np.maximum(0,-grain-1.32)*1.9)
    mottling = noise(12)*2+noise(33)*1.6+noise(72)*1.5+noise(208)*1.7
    h = grain*.19 + bumps*.69 + noise(90)*.12
    cracks = Image.new('L',(1024,1024))
    d = ImageDraw.Draw(cracks)
    def crack(x,y,a,w,n):
        for i in range(n):
            a += U(-.54,.54)
            x2,y2 = x+cos(a)*U(4,11),y+sin(a)*U(4,11)
            d.line((x,y,x2,y2),int(U(75,235)*min(1,w)), max(1,round(w)))
            if w>1 and U(0,1)<.09: crack(x,y,a+pick([-1,1]),w*.53,13)
            x,y,w=x2,y2,w*.97
    for i in range(5): crack(U(240,770),U(210,808),U(0,TAU),U(.9,2.4),random.randrange(12,54))
    p = nd.gaussian_filter(np.asarray(cracks,dtype=float),.4)/255
    val = bumps*18+dust*7+grain*6+mottling-39*p-15*nd.gaussian_filter(p,3)
    save('aggregate', rgb('747277')+val[:,:,None]+noise(40)[:,:,None]*[1,0,-1.8])
    normal('aggregate',h-p*2,.33)
    save('aggregate_r',np.stack([np.zeros_like(h),200+mottling-11*bumps+20*p,np.zeros_like(h)],-1))

    grain = noise(512,scale=512)
    val = noise(7,scale=512)*4+noise(16,scale=512)*2+noise(54,scale=512)*3+noise(196,scale=512)*5+grain*6
    save('lime',np.tile((221+val)[:,:,None],(1,1,3)))
    normal('lime',val,.015)
    ridge = noise(70,18)+noise(163,47)*.6+noise(295,82)*.45
    lenticel = np.maximum(0,noise(16,239)-1.51)
    fissure = np.maximum(0,-1.55-noise(74,9)-ridge*.47)
    core = noise(17,8)+noise(32,16)*.67+noise(138)*.2
    val = ridge*10+noise(531)*5+lenticel*38+core*10-fissure*28+noise(1024)*6
    moss = np.clip(noise(8)+noise(41)*.39+noise(252)*.27-1.45,0,1)
    save('sakura',rgb('674d49')+val[:,:,None]+moss[:,:,None]*[15,39,17])
    normal('sakura',ridge*.67+lenticel-fissure*1.4+val*.016,.43)
    val = noise(117,6,512)*8+noise(220,13,512)*8+noise(512,scale=512)*4+noise(12,5,512)*10
    save('cedar',rgb('b17d58')+val[:,:,None])
    normal('cedar',val,.021)


def flower(d,x,y,r,a,flat,palette,details=True):
    c = rgb(pick(palette))*U(.89,1.035)
    def point(s,t): return x+r*(s*cos(a)-t*sin(a)*flat),y+r*(s*sin(a)+t*cos(a)*flat)
    stroke = [(0,0),(.32,-.28),(.63,-.39),(.86,-.37),(1,-.21),(.91,-.03),(1,.06),(.95,.25),(.84,.36),(.61,.39),(.24,.24)]
    for n in range(5):
        a+=TAU/5+U(-.045,.045)
        shade=U(.92,1.08)
        petal=[point(s,t) for s,t in stroke]
        d.polygon(petal,fill=tint(c,shade))
        d.polygon([point(s*.52,t*.53) for s,t in stroke],fill=tint(c*[1,.79,.87],shade))
        if details:
            d.line([point(.16,0),point(.76,.17)],fill=tint(c*[1,.84,.89],shade),width=max(1,int(r*.034)))
            d.line(petal[2:5],fill=tint(c,shade*1.19),width=max(1,int(r*.05)))
    d.ellipse((x-r*.19,y-r*.18,x+r*.19,y+r*.18),fill='#b14055')
    if details:
        for n in range(9):
            a+=TAU/9
            px,py = point(U(.20,.44),0)
            d.line([point(0,0),(px,py)],fill='#ffdbab',width=max(1,int(.036*r)))
            t=max(1.2,r*.063)
            d.ellipse((px-t,py-t,px+t,py+t),fill='#ffdb66')


def leaf(d,x,y,r,a,flat,c):
    def point(s,t): return x+r*(s*cos(a)-flat*t*sin(a)),y+r*(s*sin(a)+flat*t*cos(a))
    pts = [(0,0),(.2,-.15),(.45,-.223),(.56,-.213),(.80,-.11),(1,0),(.78,.135),(.52,.204),(.29,.18)]
    d.polygon([point(s,t) for s,t in pts],fill=tint(c,1))
    d.polygon([point(s,t) for s,t in pts[:6]],fill=tint(c,1.18))
    d.line([point(.01,0),point(.88,0)],fill=tint(c,1.39),width=max(1,int(.026*r)))
    if r>45:
        for t in [-1,1]:
            for i in range(3):
                s=.22+i*.145
                d.line([point(s,0),point(s+.19,.137*t)],fill=tint(c,1.18),width=1)


def spray(canvas, index, mode):
    size=512
    patch=Image.new('RGBA',(size,size))
    d=ImageDraw.Draw(patch)
    palette=['fff3ef','ffe0ec','ffbbd5','fff2f6','ffe3f0','ffcce1']
    if mode=='spring':
        points=[]
        for i in range([15,11,20,9][index]):
            a=TAU*i/14+U(-.4,.4)
            dist=U(.25,1)**.5
            x,y=256+146*cos(a)*dist,253+143*sin(a)*dist
            if index==3: x=256+cos(a)*101*dist
            d.line([(252,484),((256+x)/2-19,403),(x+U(-14,14),y+41),(x,y)],fill='#684549',width=int(U(3,8)))
            for j in range(5):
                u=U(0,TAU); px,py=x+cos(u)*U(18,59),y+sin(u)*U(17,55)
                d.line([(x,y),(px,py)],fill='#aa686d',width=3)
                if U(0,1)<.3: leaf(d,x,y,U(43,78),u,.96,rgb(pick(['99624f','b0826f','c1aa77'])))
                points.append((px,py))
        for i,(x,y) in enumerate(points):
            flower(d,x,y,U(21,40) if index!=3 else U(29,44),U(0,TAU),U(.57,1),palette if i>len(points)*.28 else ['cc708a','d989a2','eb8ea7'])
    elif mode=='shrub':
        for j in range([7,6,9,5][index]):
            a=U(-.5,.5) if j else 0
            x,y=256+350*sin(a),U(95,272) if j else 129
            d.line([(256,483),((256+x)/2+U(-23,23),343),(x,y)],fill='#635835',width=5)
            for t in reversed(range(5)):
                k=t/5
                for s in [-1,1]:
                    px,py=x*(1-k)+256*k,y*(1-k)+446*k
                    c=rgb(pick(['589f66','74af59','68994b','88bd64','5f9152','a9c462']))*(1.13-k*.44)
                    leaf(d,px,py,U(65,110),-pi/2+a+s*U(.42,1.42),U(.55,1),c)
            leaf(d,x,y,82,-pi/2+a,.98,rgb('bfce67'))
    else:
        if index<3:
            for i in range(10):
                a=U(0,TAU)
                leaf(d,256+cos(a)*67,256+sin(a)*67,U(95,159),a,.96,rgb(pick(['cad65f','559651','508452'])))
            for i in range(6):
                a=TAU*i/5
                x,y=(256+cos(a)*132,256+sin(a)*132) if i<5 else (256,256)
                flower(d,x,y,U(69,103),a,U(.67,1),[['ee335b','ff6282'],['fffcda','fffefa'],['ff78ad','ff9ab6']][index])
        else:
            flower(d,256,256,238,.53,.99,['ffe3eb'])
    canvas.paste(patch,((index%2)*size,(index//2)*size))


def signs():
    font='/usr/share/fonts/opentype/ipaexfont-gothic/ipaexg.ttf'
    atlas=Image.new('RGB',(1024,1024),'#f7efe1'); d=ImageDraw.Draw(atlas)
    def text(x,y,content,size,color):
        d.text((x,y),content,font=ImageFont.truetype(font,size),fill=color,anchor='mm')
    d.rectangle((0,0,511,511),fill='#176566')
    d.rectangle((11,11,500,500),outline='white',width=6)
    text(256,123,'桜ヶ丘',130,'white'); text(256,259,'二丁目',74,'white'); text(256,390,'18 - 6',115,'white')
    d.rectangle((512,0,1023,511),fill='#115495')
    d.polygon([(767,40),(982,376),(557,376)],fill='white')
    for x,y,a in [(733,174,1),(819,234,.67)]:
        d.ellipse((x-25*a,y-28*a,x+25*a,y+22*a),fill='#115495')
        for pts in [[(0,28),(0,103)],[(-39,167),(0,102),(38,167)],[(-54,92),(-4,37),(56,98)]]:
            d.line([(x+u*a,y+v*a) for u,v in pts],fill='#115495',width=round(29*a))
    text(768,443,'通 学 路',74,'white')
    d.rectangle((0,512,511,1023),fill='#f7e9d3')
    d.rectangle((9,521,503,1014),outline='#592e28',width=8)
    text(256,737,'藤 原',152,'#4c3230'); text(256,907,'FUJIWARA',56,'#4c3230')
    d.rectangle((512,512,1023,1023),fill='#b43236')
    text(768,681,'郵 便',95,'#ffefdd'); text(768,855,'POST',86,'#ffefdd')
    atlas.save(out/'signs.png')
    img=Image.new('RGB',(512,512),'#c0e5fa'); d=ImageDraw.Draw(img)
    for i in range(240):
        x,y=U(0,512),U(0,212);r=U(3,26)
        if abs(x-202)+y>191: d.ellipse((x-r,y-r,x+r,y+r),fill=pick(['#f9ceda','#ffeaec','#ffd6e1','#7a9e55']))
    d.ellipse((-256,227,768,740),fill='#7e7881')
    for side in [1,-1]:
        x=238+side*23
        edge=256+side*286
        d.polygon([(x,242),(edge,415),(edge,147),(x,208)],fill='#e5cee2' if side==1 else '#866657')
        d.line([(x,208),(edge,147)],fill='#6d696b',width=10)
        d.line([(x,249),(edge,435)],fill='#fff2dc',width=7)
    for i in range(8): d.ellipse((i*22+48,i*22+55,400-i*11,304-i*8),outline='#ffffff',width=1)
    img=img.filter(ImageFilter.GaussianBlur(2))
    img.save(out/'mirror.png')


if __name__ == '__main__':
    for mode in ['spring','shrub','flowers']:
        atlas=Image.new('RGBA',(1024,1024))
        for i in range(4): spray(atlas,i,mode)
        dilate(mode,atlas)
    signs()
    surfaces()
