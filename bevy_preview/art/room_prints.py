"""Ink and gouache illustrations for the reading room, in image coordinates."""
import numpy as np
import random
from math import cos, sin, pi, tau


class Paper:
    def __init__(self,w,h,base):
        self.p = np.empty((h,w,3),np.float32)
        self.p[:] = tuple(bytes.fromhex(base))
        self.h,self.w = h,w
        self.r = random.Random(5)

    def brush(self,x,y,a,b,t,c):
        co,si=cos(t),sin(t)
        u,v=abs(co*a)+abs(si*b)+1,abs(si*a)+abs(co*b)+1
        x0,x1=max(0,int(x-u)),min(self.w,int(x+u+1))
        y0,y1=max(0,int(y-v)),min(self.h,int(y+v+1))
        if x0>=x1 or y0>=y1: return
        j,i=np.ogrid[y0:y1,x0:x1]
        m=(((i-x)*co+(j-y)*si)/a)**2+(((i-x)*si-(j-y)*co)/b)**2<1
        self.p[y0:y1,x0:x1][m]=tuple(bytes.fromhex(c))

    def stroke(self,x,y,u,v,w,c):
        dx,dy=u-x,v-y
        self.brush(x+dx/2,y+dy/2,np.hypot(dx,dy)/2+w,w,np.arctan2(dy,dx),c)

    def seal(self,x,y):
        self.p[y:y+28,x:x+23]=[185,61,34]
        for dx,dy,u,v in [(3,4,20,4),(7,2,7,24),(15,2,15,24),(4,11,19,11),(4,22,18,22),(4,18,8,13)]:
            self.stroke(x+dx,y+dy,x+u,y+v,1,'f5e8cb')

    def mist(self):
        w,h=self.w,self.h
        self.p[:]=np.linspace([127,170,184],[255,232,187],h)[:,None,:]
        uu=self.r.uniform
        self.brush(.3*w,.38*h,.15*h,.15*h,0,'e67e52')
        for _ in range(16):
            self.brush(uu(0,w),uu(.27,.49)*h,uu(.06,.23)*w,uu(1,5),0,'fee4bc')
        for k,(color,accent) in enumerate([('a3b5b4','91a8ab'),('718e98','64838c'),('436579','375b6d'),('254558','213e50')]):
            phase=uu(0,6)
            drift=0
            for i in range(w):
                drift=drift*.95+uu(-2.1,2.1)
                f=i/w
                height=(.53+k*.082+.04*sin(f*10+phase)+.027*cos(f*24+phase)+.025*sin(f*16)-.18*(1-f if k%2 else f))
                y=int(height*h+drift)
                self.p[y:,i]=tuple(bytes.fromhex(color))
                if i%5==0:
                    self.stroke(i,y,i-15,y+uu(3,18),uu(1,5),accent)
                if k>1 and self.r.random()<.4:
                    self.stroke(i,y+5,i,y-uu(2,14),1.7,accent)
        self.p[int(.69*h):]=np.linspace([132,171,177],[60,97,116],h-int(.69*h))[:,None,:]
        for _ in range(650):
            x,y=uu(0,w),uu(.69,1)*h
            c=self.r.choice(['89aeae','b3c6bd','537484'])
            if abs(x-.3*w)<uu(0,.12)*w: c='ffcf96'
            self.brush(x,y,uu(2,36),uu(.3,1.6),0,c)
        for i in range(140):
            x=uu(.57,1)*w
            y=h*(1.04-(x/w-.57)*.58)
            self.brush(x,y,65,27,0,'1d3845')
            z=uu(2,42)*(x/w)**3
            self.stroke(x,y,x,y-z,1.1,'1d3845')
            for j in range(6):
                self.brush(x,y-z*(j+1)/6,z*(.25-j*.032)+.3,z*.1+.1,0,'1d3845')
        for x,y in [(w*.62,h*.2),(w*.70,h*.16),(w*.68,h*.23)]:
            self.stroke(x-11,y-6,x,y+1,1.7,'284354');self.stroke(x,y+1,x+10,y-5,1.7,'284354')
        self.seal(30,30)

    def spring(self,night):
        w,h=self.w,self.h
        uu=self.r.uniform
        self.brush(.51*w,.33*h,.294*w,.294*w,0,'ecc078' if night else 'de6d47')
        def branch(x,y,size,t,level):
            X=x+size*cos(t);Y=y+size*sin(t)
            self.stroke(x,y,X,Y,.51+level*1.12,'6e4635' if night else '4a492e')
            if level>0:
                branch(X,Y,size*uu(.69,.89),t+uu(-.28,.41),level-1)
                branch(X,Y,size*uu(.58,.83),t+uu(.37,.74)*self.r.choice([-1,1]),level-1)
            if level<=2:
                if night:
                    for _ in range(6):
                        bx=X+uu(-17,17);by=Y+uu(-24,21);d=uu(3,11)
                        for j in range(5):
                            a=j*tau/5
                            self.brush(bx+d*cos(a),by+d*sin(a),d,d*.67,a,self.r.choice(['f9ceb8','fff2d5','eb9390']))
                        self.brush(bx,by,d*.48,d*.48,0,'d07152')
                else:
                    for a in [t+1,t-.59]:
                        b=uu(18,37)
                        self.brush(X+b*cos(a),Y+b*sin(a),b,b*.42,a,self.r.choice(['45615b','224340','718563','718663']))
                        self.stroke(X,Y,X+1.7*b*cos(a),Y+1.7*b*sin(a),.85,'cfb472')
        if night:
            branch(-60,.84*h,.21*w,-.45,5)
            branch(w+23,.2*h,.25*w,2.63,4)
            for _ in range(48):
                self.brush(uu(0,w),uu(0,h),uu(2,6),uu(1,3),uu(0,pi),'ffd3ae')
        else:
            for s in [-1,1]: branch(.52*w,.89*h,.31*w,-pi/2+s*.25,4)
        self.seal(36,h-75)

    def finish(self):
        noise=np.random.default_rng(7).normal(0,4,(self.h,self.w,1)).astype(np.float32)
        return (self.p[::-1]+noise)/255


def prints():
    pine=Paper(896,608,'f5e8ce');pine.mist()
    ume=Paper(512,768,'153248');ume.spring(True)
    sprig=Paper(512,768,'fff2d6');sprig.spring(False)
    return pine.finish(),ume.finish(),sprig.finish()


def sprays(pink):
    # A cutout of an individual spray, reused at different pitches across the canopy.
    p=Paper(512,512,'000000')
    r=p.r.uniform
    palette=['ffe8e9','ffdde6','ffc3d7','fda2b9','fdf1e8'] if pink else ['a2c951','63893a','78a652','a4c963','c6de7e']
    for i in range(13):
        x,y=254+r(-64,64),224+r(-39,43)
        t=i*tau/13
        for j in range(4):
            u,v=x+cos(t)*r(21,53),y+sin(t)*r(28,61)
            p.stroke(x,y,u,v,3-.48*j,'916851')
            for k in range(16):
                a=r(0,tau)
                b=r(0,51)
                cx=u+cos(a)*b;cy=v+sin(a)*b
                if pink:
                    s=r(3,9)
                    tone=p.r.choice(palette)
                    for l in range(5):
                        t1=a+l*tau/5
                        p.brush(cx+s*cos(t1),cy+s*sin(t1),s,s*.72,t1,tone)
                    p.brush(cx,cy,s*.59,s*.55,0,'da7b8e')
                else:
                    p.brush(cx,cy,r(10,23),r(4,9),a,p.r.choice(palette))
                    p.stroke(cx-cos(a)*8,cy-sin(a)*8,cx+cos(a)*11,cy+sin(a)*11,.8,'bdce78')
            x,y=u,v
    return np.dstack((p.finish(),(p.p[::-1,:,0]!=0).astype(np.float32)))
