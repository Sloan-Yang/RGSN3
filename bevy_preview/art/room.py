"""春の午後 / afternoon at home. Build with Blender 5 in background mode."""
from collections import defaultdict
from contextlib import contextmanager
from functools import lru_cache
from math import sin, cos, sqrt, atan2, pi, tau, exp, copysign, radians
from pathlib import Path
import random
import sys

import bpy
import numpy as np
from mathutils import Vector, Matrix, Euler
from mathutils.bvhtree import BVHTree

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT.parent / 'target' / 'bevy_art' / 'room'
OUT.mkdir(parents=True, exist_ok=True)
(ROOT / 'assets').mkdir(exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.unit_settings.system = 'METRIC'
scene.render.image_settings.file_format = 'PNG'
scene.view_settings.view_transform = 'AgX'
scene.view_settings.look = 'AgX - Medium High Contrast'
scene.world = bpy.data.worlds.new('Spring daylight')
scene.world.color = (.44,.55,.73)
R = random.Random(4421)
rnd, choice = R.uniform, R.choice
rng = np.random.default_rng(31)
V = Vector
Z = V((0,0,1))


@lru_cache(None)
def rgb(s):
    return tuple(((c/255+.055)/1.055)**2.4 if c>10 else c/3294.6 for c in bytes.fromhex(s))


def texture(name, a, data=False):
    h, w = a.shape[:2]
    im = bpy.data.images.new(name,width=w,height=h,alpha=a.shape[-1]==4)
    im.colorspace_settings.name = 'Non-Color' if data else 'sRGB'
    buf = np.ones((h,w,4), np.float32)
    buf[:,:,:4 if a.shape[-1]==4 else 3] = a.clip(0,1)
    im.pixels.foreach_set(buf.ravel())
    im.filepath_raw = str(OUT/(name+'.png'))
    im.file_format = 'PNG'
    im.save()
    im.pack()
    return im


def noise(h,w,ny,nx):
    # Wrap at both edges; each octave shares the same texture period.
    def coord(n,k):
        x = np.arange(n,dtype=np.float32)*k/n
        i = x.astype(np.int32)
        x -= i
        return i, (i+1)%k, x*x*(3-2*x)
    i,j,f = coord(w,nx)
    a,b,g = coord(h,ny)
    q = rng.standard_normal((ny,nx),dtype=np.float32)
    u = q[:,i]*(1-f) + q[:,j]*f
    return u[a]*(1-g[:,None]) + u[b]*g[:,None]


def micro(name, height, rough, factor):
    dx = np.roll(height,1,axis=1)-np.roll(height,-1,axis=1)
    dy = np.roll(height,1,axis=0)-np.roll(height,-1,axis=0)
    n = np.stack((dx*factor,dy*factor,np.ones_like(dx)),axis=2)
    n /= np.linalg.norm(n,axis=2,keepdims=True)
    normal = texture(name+' normal',n*.5+.5,True)
    mr = np.ones_like(n)
    mr[:,:,1] = rough
    mr[:,:,2] = 0
    return normal, texture(name+' finish',mr,True)


def oak():
    h,w = 1024,2048
    y,x = np.mgrid[:h,:w].astype(np.float32)
    warp = 6*noise(h,w,13,4)+1.9*noise(h,w,50,5)+.28*noise(h,w,194,31)
    for _ in range(19):
        u = (x-rnd(100,w-100))/rnd(38,94)
        v = (y-rnd(90,h-90))/rnd(12,28)
        warp += v*np.exp(-u*u-v*v)*29
    veins = y + warp
    q = np.sin(veins*tau*91/h + .36*noise(h,w,110,11))
    ribbon = np.sin(veins*tau*18/h + 3.4*noise(h,w,13,3))
    pore = np.maximum(noise(h,w,880,300)-1.05,0)
    value = (.908+.033*noise(h,w,30,4)+.027*noise(h,w,380,15)+.031*ribbon
             -.071*np.maximum(q,0)**4-.079*pore+.016*noise(h,w,h,w))
    col = np.stack((value,.82*value+.144,.77*value+.171),axis=2)
    norm, mr = micro('Rift oak', value-.04*pore,.393+.36*(1-value)+.019*q, .92)
    return texture('Rift oak',col),norm,mr


def twill():
    n = 512
    y,x = np.mgrid[:n,:n].astype(np.float32)
    strand = np.cos((x+y)*tau/8)*np.cos((x-y)*tau/8)
    m = noise(n,n,38,124)*.019+noise(n,n,142,33)*.025+noise(n,n,n,n)*.045
    a = .91+m+.047*strand+.02*noise(n,n,14,12)
    return texture('Linen slub',a[:,:,None]), *micro('Linen slub',a,.82+m,1.35)


mats = {}
def material(name,rough=.53,metal=0.,maps=(),emission=0.):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    mat.use_backface_culling = True
    graph = mat.node_tree
    nodes,link = graph.nodes,graph.links.new
    bs = nodes.get('Principled BSDF')
    bs.inputs['Roughness'].default_value = rough
    bs.inputs['Metallic'].default_value = metal
    def node(kind,x,y):
        n = nodes.new('ShaderNode'+kind)
        n.location=(x,y)
        return n
    # glTF exports the active color attribute as COLOR_0; multiply it only for editing.
    vc = node('VertexColor',-720,510)
    vc.layer_name = 'Pigment'
    diffuse = vc.outputs['Color']
    if maps:
        def image(im,y):
            n = node('TexImage',-750,y)
            n.image = im
            return n.outputs[0]
        albedo = image(maps[0],290)
        mix = node('MixRGB',-360,390)
        mix.blend_type='MULTIPLY'
        mix.inputs[0].default_value=1.
        link(diffuse,mix.inputs[1]); link(albedo,mix.inputs[2])
        diffuse = mix.outputs[0]
        if len(maps)==3:
            n = node('NormalMap',-280,-280)
            link(image(maps[1],-280),n.inputs['Color']); link(n.outputs[0],bs.inputs['Normal'])
            split = node('SeparateColor',-380,-640)
            link(image(maps[2],-640),split.inputs[0])
            link(split.outputs[1],bs.inputs['Roughness']); link(split.outputs[2],bs.inputs['Metallic'])
    link(diffuse,bs.inputs['Base Color'])
    if emission:
        bs.inputs['Emission Color'].default_value=(1.,.71,.44,1.)
        bs.inputs['Emission Strength'].default_value=emission
    mats[name] = mat
    return name


WOOD = material('Quarter sawn oak',maps=oak())
FAB = material('Yarn dyed twill',maps=twill())
MAT = material('Eggshell')
POT = material('Celadon',.24)
MET = material('Satin metal',.31,.73)
LIT = material('Washi lantern',.49,emission=.28)
OUTDOOR = material('Spring garden',.83)
LEAF = material('Foliage',.62)
mats[LEAF].use_backface_culling = False
mats[OUTDOOR].use_backface_culling = False
brass='bd9459'
walnut='825239'
oak_color='bf8854'
ash='e2b989'
ink='373239'
milk='fff7e4'
iro='29394f'


class Batch:
    def __init__(self):
        self.v=[]; self.c=[]; self.uv=[]; self.f=[]; self.smooth=[]

    def add(self,verts,faces,col,uv=None,smooth=True,shade=None):
        n = len(self.v)
        if isinstance(col,str): col=rgb(col)
        self.v.extend(transform @ V(p) for p in verts)
        if shade is not None:
            self.c.extend((col[0]*q,col[1]*q,col[2]*q,1) for q in shade)
        else:
            self.c.extend([(*col,1)]*len(verts))
        if uv is not None: self.uv.extend(uv)
        self.f.extend(tuple(n+i for i in f) for f in faces)
        self.smooth.extend([smooth]*len(faces))


batches=defaultdict(Batch)
transform=Matrix.Identity(4)
def section(name):
    global group
    group=name


@contextmanager
def place(p,rot=(0,0,0),scale=None):
    global transform
    prev=transform
    transform=prev @ Matrix.Translation(p) @ Euler(rot).to_matrix().to_4x4()
    if scale:
        transform=transform @ Matrix.Diagonal((*scale,1.))
    try:
        yield
    finally:
        transform=prev


@lru_cache(None)
def cells(nx,ny,reverse=False):
    faces=[]
    for j in range(ny):
        for i in range(nx):
            k=j*(nx+1)+i
            f=(k,k+1,k+nx+2,k+nx+1)
            faces.append(f[::-1] if reverse else f)
    return faces


def patch(mat,col,nx,ny,point,reverse=False,scale=(1,1),shade=None,smooth=True):
    coords = [(i/nx,j/ny) for j in range(ny+1) for i in range(nx+1)]
    v = [point(u,t) for u,t in coords]
    light = [shade(u,t) for u,t in coords] if shade else None
    uv = [(u*scale[0],t*scale[1]) for u,t in coords]
    batches[group,mat].add(v,cells(nx,ny,reverse),col,uv,smooth,light)


def box(p,d,col,r=0,mat=MAT,grain=None,step=0,seg=2,shade=None):
    # Each face carries its own continuous grain projection, including the rolled lip.
    h=tuple(s*.5 for s in d)
    r=min(r,min(h)*.99)
    if grain is None: grain=d.index(max(d))
    u0,v0=rnd(0,1),rnd(0,1)
    intervals=[]
    for size in h:
        a=size-r
        k=max(1,round(a*2/step)) if step else 1
        body=[a*(2*j/k-1) for j in range(k+1)]
        if r:
            lip=[a+r*i/seg for i in range(1,seg+1)]
            body=[-q for q in reversed(lip)]+body+lip
        intervals.append(body)
    for face in range(3):
        x,y=(face+1)%3,(face+2)%3
        for sign in (-1,1):
            pts=[];uv=[];light=[]
            for b in intervals[y]:
                for a in intervals[x]:
                    q=[0.,0.,0.];q[x]=a;q[y]=b;q[face]=sign*h[face]
                    if r:
                        excess=[copysign(max(0.,abs(q[i])-h[i]+r),q[i]) for i in range(3)]
                        f=r/sqrt(sum(e*e for e in excess))-1
                        q=[q[i]+e*f for i,e in enumerate(excess)]
                    pt=tuple(q[i]+p[i] for i in range(3))
                    pts.append(pt)
                    u,v=(b,a) if grain==y else (a,b)
                    uv.append((u0+u/2.95,v0+v/1.475) if mat==WOOD else (u*3.8,v*3.8))
                    light.append((.91+.09*(q[2]/h[2]))*(shade(*pt) if shade else 1))
            batches[group,mat].add(pts,cells(len(intervals[x])-1,len(intervals[y])-1,sign<0),col,uv,bool(r),light)


def wood(p,d,c=oak_color,r=.005,**kwargs):
    box(p,d,c,r,WOOD,**kwargs)


def lathe(p,profile,c,mat=POT,n=28):
    # (radius, height) pairs ordered up the outside and down the inside.
    with place(p):
        def point(u,t):
            r,z=profile[round(t*(len(profile)-1))]
            return (max(.00005,r)*cos(tau*u),max(.00005,r)*sin(tau*u),z)
        patch(mat,c,n,len(profile)-1,point,scale=(max(v[0] for v in profile)*22,1.2),shade=lambda u,t:.85+.15*sin(t*pi))


def ball(p,d,c,mat=POT,n=14):
    patch(mat,c,n,n//2,lambda u,t:(p[0]+d[0]*cos(tau*u)*sin(.001+(pi-.002)*t),p[1]+d[1]*sin(tau*u)*sin(.001+(pi-.002)*t),p[2]-d[2]*cos(t*pi)),shade=lambda u,t:.76+.24*t)


def tube(path,r,c,mat=MAT,n=9,cap=True):
    path=[V(p) for p in path]
    pts=[];uv=[];light=[]
    axis=None
    for j,p in enumerate(path):
        d=(path[min(j+1,len(path)-1)]-path[max(j-1,0)]).normalized()
        if axis is None: axis=d.orthogonal()
        axis=(axis-d*axis.dot(d)).normalized()
        side=d.cross(axis)
        radius=r[j] if isinstance(r,(tuple,list)) else r
        for i in range(n+1):
            a=tau*i/n
            pts.append(p+radius*(cos(a)*axis+sin(a)*side))
            uv.append((j/(len(path)-1),i/n*.22))
            light.append(.83+.17*j/(len(path)-1))
    b=batches[group,mat]
    b.add(pts,cells(n,len(path)-1),c,uv,True,light)
    if cap:
        b.add(pts[:n],(tuple(reversed(range(n))),),c,uv[:n],False)
        b.add(pts[-n-1:-1],(tuple(range(n)),),c,uv[-n-1:-1],False)


def rod(a,b,r,c,mat=MAT,n=12):
    tube([a,b],r,c,mat,n)


def ring(p,r,s,c,mat=MAT,n=32):
    tube([(p[0]+r*cos(tau*i/n),p[1]+r*sin(tau*i/n),p[2]) for i in range(n+1)],s,c,mat,7,False)


def vessel(p,h,w,c,shape='vase',mat=POT):
    profiles={
      'vase':[(.001,0),(.64,0),(.67,.02),(.86,.09),(1,.34),(.97,.51),(.84,.65),(.43,.77),(.37,.84),(.37,.96),(.42,.98),(.41,1),(.31,1),(.29,.82),(.04,.58)],
      'pot':[(.001,0),(.72,0),(.75,.04),(.97,.85),(1,.91),(1,.98),(.96,1),(.9,1),(.88,.84),(.02,.68)],
      'cup':[(.001,0),(.72,0),(.75,.065),(.86,.11),(.96,.3),(1,.975),(.98,1),(.91,1),(.89,.36),(.83,.23),(.56,.14),(.001,.14)],
      'dish':[(.001,0),(.48,0),(.49,.14),(.78,.32),(1,.83),(.99,1),(.91,.86),(.68,.38),(.001,.26)],
      'bowl':[(.001,0),(.4,0),(.41,.1),(.56,.14),(.78,.38),(.96,.79),(1,.98),(.95,1),(.92,.8),(.76,.46),(.52,.23),(.001,.15)]}
    lathe(p,[(x*w,z*h) for x,z in profiles[shape]],c,mat)


sys.dont_write_bytecode=True
sys.path.insert(0,str(Path(__file__).parent))
from room_prints import prints,sprays


def canopy(name,pink):
    material(name,.72,maps=(texture(name,sprays(pink)),))
    m=mats[name]
    m.use_backface_culling=False
    m.surface_render_method='DITHERED'
    tree=m.node_tree
    image=next(n for n in tree.nodes if n.type=='TEX_IMAGE')
    alpha=tree.nodes.new('ShaderNodeMath')
    alpha.operation='GREATER_THAN'
    alpha.inputs[1].default_value=.4
    alpha.location=(-290,70)
    tree.links.new(image.outputs['Alpha'],alpha.inputs[0])
    tree.links.new(alpha.outputs[0],tree.nodes.get('Principled BSDF').inputs['Alpha'])
    return name


SAKURA=canopy('Yoshino',True)
MAPLE=canopy('New foliage',False)

landscape,moon,botanical = [material(name,.67,maps=(texture(name,data),)) for name,data in zip(('Lake at dawn','Plum moon','April'),prints())]


def picture(p,w,h,print_mat,rot=0,frame=walnut):
    with place(p,(0,0,rot)):
        box((0,-.018,0),(w,.036,h),'e9dfcb',.004)
        for s in (-1,1):
            wood((s*(w-.029)/2,-.032,0),(.029,.062,h),frame)
            wood((0,-.032,s*(h-.029)/2),(w-.058,.062,.029),frame)
            box((s*(w-.067)/2,-.043,0),(.007,.011,h-.067),brass,.001,MET)
            box((0,-.043,s*(h-.067)/2),(w-.067,.011,.007),brass,.001,MET)
        patch(print_mat,'ffffff',1,1,lambda u,t:((u-.5)*(w-.146),-.039,(t-.5)*(h-.146)))


section('01  Kashi | lacquered oak floor')
# Joint spacing and the small breaks in reflected light are geometry, not painted lines.
box((0,.7,-.073),(8.32,11.7,.097),'543833')
def floor_shade(x,y,z):
    k=min(1.,min(4-abs(x),5+y,4.41-y if x<2.1 else 6.2-y)*2.3)
    return .71+.28*max(0,k)+.075*exp(-((x+3.5)**2+.22*y*y))


floor_colors=['daa470','e7b781','edbd8e','e7b27e','efbb87','e3ad7b','d7a16e','e7b882','f2c493']
for row in range(59):
    x=-4.03
    while x<4.03:
        length=min(rnd(1.4,3.3) if x>-4.03 else rnd(.5,3),4.03-x)
        if 0<4.03-x-length<.45:length=4.03-x
        wood((x+length/2,-4.9+row*.195,-.012),(length-.0007,.1943,.024),choice(floor_colors),.0014,grain=0,seg=1,step=.123,shade=floor_shade)
        x+=length


section('02  Shell | lime and cedar')
cream='fff7e9'
def wall_shade(x,y,z):
    d=min(abs(4-abs(x)),abs(4.43-y))
    return .73+.215*min(max(0,z),1)-.17*exp(-abs(z-3.05)*6)-.07*exp(-abs(z-.77)*11)+.09*min(d,1.)


def ceiling_shade(x,y,z):
    return .84-.21*exp(-abs(4-abs(x))*5)-.19*exp(-min(abs(y-4.44),abs(y+5))*5)


def wall(p,d):
    box(p,d,cream,step=.28,shade=wall_shade)


box((0,.6,3.13),(8.34,11.56,.16),'fff9ef',step=.4,shade=ceiling_shade)
wall((4.1,.62,1.525),(.2,11.44,3.05))
wall((0,-5.1,1.525),(8.2,.2,3.05))
wall((0,6.3,1.525),(8.2,.2,3.05))
wall((-4.1,-3.975,1.525),(.2,2.05,3.05))
wall((-4.1,4.29,1.525),(.2,3.82,3.05))
wall((-4.1,-.285,2.725),(.2,5.33,.65))
wall((-4.1,-.285,.028),(.2,5.33,.056))
wall((-3.2,4.53,1.525),(1.6,.20,3.05))
wall((1.95,4.53,1.525),(.30,.20,3.05))
wall((-.30,4.53,.515),(4.2,.20,1.03))
wall((-.30,4.53,2.565),(4.2,.20,.97))
wall((2.0,5.4,1.525),(.19,1.6,3.05))


def rails(p,length,angle,panels=True):
    with place(p,(0,0,angle)):
        wood((0,-.021,3.021),(length,.044,.058),'77513a')
        wood((0,-.035,3.003),(length,.025,.018),'a67b51')
        if panels:
            box((0,-.013,.37),(length,.029,.74),'f2e5d0',step=.26,shade=wall_shade)
            wood((0,-.035,.052),(length,.055,.104),'966446')
            wood((0,-.048,.755),(length,.085,.052),'906143')
            wood((0,-.033,.711),(length,.039,.035),'c09166')
            n=round(length/.92)
            for i in range(n+1):
                wood(((i/n-.5)*(length-.037),-.037,.41),(.036,.041,.614),'b58962',.003)
rails((4,.6,0),11.2,-pi/2)
rails((-4,-3.975,0),2.05,pi/2)
rails((-4,3.405,0),2.05,pi/2)
rails((-4,-.285,0),5.33,pi/2,False)
rails((-.95,4.43,0),6.10,0)
rails((0,-5,0),8,pi)
rails((3.05,6.20,0),1.9,0)
rails((2.1,5.315,0),1.77,pi/2)
wood((2.075,4.509,1.525),(.112,.285,3.05),oak_color,.009)
for j in range(12):
    wood((-3.959+j*.036,4.391,1.914),(.024,.067,2.172),ash,.003)
picture((-3.015,4.429,1.826),.717,1.089,botanical)
picture((4,2.17,1.744),1.355,.924,landscape,-pi/2)
picture((4,.532,1.793),.625,.794,botanical,-pi/2,ink)
picture((4,-1.127,1.753),.934,1.333,moon,-pi/2)
picture((3.06,6.19,1.67),.87,.602,landscape)
for x,y,z in [(3.918,1.31,.34),(3.918,-3.3,.34),(-3.917,2.82,.33),(3.918,3.83,1.19)]:
    box((x,y,z),(.031,.095,.136),'f6f0e2',.008)
    for j in (-1,1):
        box((x-.015*(1 if x>0 else -1),y,z+j*.029),(.012,.06,.045),'dfd9ce',.005)


section('03  Terrace screens | hinoki and bronze')
# Flow-through transoms: no opaque pane over the sun aperture.
for y in (-2.95,2.38):
    wood((-4.064,y,1.221),(.288,.082,2.438),'8e6546')
for z in (.056,2.40):
    wood((-4.063,-.285,z),(.282,5.458,.073),'966848')
    for x in (-4.09,-4.006):
        box((x,-.285,z+(.034 if z<1 else -.034)),(.015,5.32,.024),'b6ab98',.003,MET)
for i in range(4):
    with place((-4.082+.066*(i in (1,2)),-2.95+(i+.5)*5.33/4,1.221)):
        for s in (-1,1):
            wood((0,.638*s,0),(.058,.055,2.28),'93674a')
            wood((0,0,1.097*s),(.056,1.23,.085),'996d4a')
            wood((.013,.602*s,0),(.038,.017,2.111),'d3a77b',.002)
            wood((.013,0,1.046*s),(.037,1.212,.017),'d3a77b',.002)
            box((0,.59*s,0),(.026,.007,2.077),ink)
        if i in (1,2):
            y=.635*(1 if i==1 else -1)
            box((.042,y,-.128),(.029,.047,.205),ink,.005,MET)
            tube([(.043,y,-.05),(.081,y,-.068),(.081,y,-.197),(.043,y,-.214)],.009,brass,MET)


section('04  Fujiiro | tied linen drapery')
rod((-3.786,-3.417,2.507),(-3.786,2.845,2.507),.018,'9e805e',MET)
for y in (-3.417,2.845):
    ball((-3.786,y,2.507),(.035,.054,.035),brass,MET)
    rod((-3.786,y,2.507),(-4,y,2.507),.014,brass,MET)
for s in (-1,1):
    y=-.285+s*2.711
    def drape(u,t):
        z=.039+2.421*t
        gather=abs((z-1.135)/1.325)**.81
        w=.211+.538*gather
        phase=tau*(u*7+.062*sin(5*t+u*7)+.03*cos(t*11+u*12))
        x=-3.777+(.026+.063*gather)*(cos(phase)+.182*sin(2*phase))-.068*sin(t*pi)**2
        return (x,y+s*(.067-.119*gather+w*(u-.5)),z+.018*cos(tau*u*7)*(1-t)**8)
    def folds(u,t):
        return (.86+.11*cos(tau*u*7))*(.88+.12*t)
    patch(FAB,'8b96b2',112,48,drape,s<0,(3,8.5),folds)
    for u0 in (.01,.985):
        tube([drape(u0,i/48) for i in range(49)],.008,'b3bad1',FAB,6)
    for z0 in (.016,.977):
        tube([drape(i/112,z0) for i in range(113)],.005,'aab2cc',FAB,6)
    for i in range(15):
        x1,y1,z1=drape(i/14,1)
        with place((-3.786,y1,2.494),(pi/2,0,0)):
            ring((0,0,0),.032,.005,'d1b086',MET,n=14)
    for j in (-1,0,1):
        tube([(-3.705+.082*cos(i*tau/28),y+s*.064+.164*sin(i*tau/28),1.135+.012*j-.033*cos(i*tau/28)) for i in range(29)],.009,'b89461',FAB)
    for j in (-1,1):
        tube([(-3.627,y+s*.064,1.115),(-3.602,y+s*.064+j*.024,1.057),(-3.587,y+s*.064+j*.045,.976+j*.041)],.007,brass)
        lathe((-3.587,y+s*.064+j*.045,.876+j*.041),[(.034,0),(.02,.071),(.016,.09),(.021,.102),(.001,.106)],brass,FAB,14)


section('05  Split air conditioner')
with place((-4,-.233,2.759),(0,0,pi/2)):
    box((0,-.125,0),(1.536,.258,.401),'e1dfd9',.047,seg=4)
    box((0,-.214,.054),(1.55,.143,.285),'f5f4f1',.037,seg=4)
    box((0,-.282,.062),(1.424,.014,.146),'949391',.006)
    for j in range(9): box((0,-.294,.002+j*.015),(1.419,.017,.009),'eeefed',.002)
    box((0,-.221,-.139),(1.363,.062,.092),'35363c',.022)
    for j in range(10):box(((j-4.5)*.128,-.25,-.139),(.009,.014,.087),'888985',.002)
    with place((0,-.271,-.142),(-.33,0,0)):
        box((0,0,0),(1.349,.083,.016),'eae9e6',.006)
    box((.622,-.287,-.059),(.062,.008,.018),'434f58',.003)
    box((.633,-.291,-.059),(.012,.005,.01),'8af9ac',.001,LIT)
    box((0,-.287,-.057),(.093,.006,.013),'9aa3ab',.002,MET)


def cushion(p,d,c,piping,soft=.30,throw=False):
    # Superelliptic cross-sections with a gathered crease and slight compression
    # in the middle. Coordinates are laid flat; roll up the piece for backrests.
    a,b,h=(v*.5 for v in d)
    def power(x,q):return copysign(abs(x)**q,x)
    def shape(u,t):
        arg=tau*u
        e=pi*(t-.5)
        st=power(sin(e),soft)
        ct=power(cos(e),soft)
        x=power(cos(arg),soft)*ct
        y=power(sin(arg),soft)*ct
        band=exp(-((1-max(abs(x),abs(y)))*7)**2)
        crease=sin(18*x+7*y+st)*sin(7*y-2*x+st*1.8)*band
        if throw:
            # Squared 'ears' at the pillow corners, pinched sides and a satin welt.
            st*=1-.115*x*x*y*y
            x*=1-.105*(1-y*y)*band
            y*=1-.10*(1-x*x)*band
            st+=.065*crease
        else:
            st+=.023*crease
            st-=.051*exp(-(x*x+y*y)*5)*max(0.,st)
        return (p[0]+a*x,p[1]+b*y,p[2]+h*st)
    def shade(u,t):
        return .66+.34*min(1,2*t)+.02*cos(tau*u*11)-.07*exp(-((t-.5)*25)**2)
    patch(FAB,c,72,32,shape,scale=((a+b)*23,(h+b)*6),shade=shade)
    for t in ((.5,) if throw else (.383,.617)):
        pts=[shape(i/96,t) for i in range(97)]
        tube(pts,.0048 if throw else .004,piping,FAB,7,False)


def sofas(p,angle):
    with place(p,(0,0,angle)):
        for x in (-1.044,1.044):
            for y in (-.327,.345):
                rod((x*1.02,y*1.12,.018),(x,y,.183),(.032,.052),walnut,WOOD)
                rod((x*1.02,y*1.12,.013),(x*1.019,y*1.105,.045),.033,brass,MET)
        wood((0,0,.155),(2.271,.879,.104),'684530',.03)
        box((0,0,.239),(2.417,.942,.185),'394764',.071,FAB,step=.17,seg=4)
        with place((0,.339,.565),(-.14,0,0)):
            box((0,0,0),(2.363,.197,.736),'3e5072',.087,FAB,step=.15,seg=5)
        for i in (-1,1):
            with place((i*1.114,-.016,.461),(.122,-i*.081,0)):
                box((0,0,0),(.229,.979,.406),'4b6086',.094,FAB,step=.127,seg=5)
                cushion((0,-.003,.159),(.254,.954,.158),'50668d','7585a4')
            cushion((i*.499,-.075,.389),(.998,.871,.204),'51678f','7c8eaf',.277)
            with place((i*.513,.245,.702),(1.366,.008*i,.01*i)):
                cushion((0,0,0),(1.046,.624,.294),'526991','808eae',.313)
        for i,c,pipe in [(-1,'4d8583','e3b778'),(1,'ded2b2','d5b077')]:
            with place((i*.828,-.034,.663),(1.214,-.247*i,-.461*i)):
                cushion((0,0,0),(.472,.475,.206),c,pipe,.605,True)
                if i<0:
                    for u in (-1,1):
                        tube([(u*.071,.186*j/18,.102*(.938-.239*(j/18)**2)) for j in range(-18,19)],.0027,'dbb164',FAB,6)
        with place((.55,-.061,.616),(1.11,.09,-.17)):
            cushion((0,0,0),(.373,.342,.148),'b06d43','f8d598',.586,True)


section('06  Indigo | custom split seats')
sofas((-1.86,.576,.009),0)
section('07  Indigo | chaise return')
with place((-.437,-1.941,.009),(0,0,-pi/2),(.957,1.,.908)):
    sofas((0,0,0),0)
    # A folded cotton throw over the near back cushion. Follow the sloped
    # upholstery profile, with larger fluting at the loose fringed end.
    profile=[(.059,.639),(.086,.751),(.117,.888),(.142,.968),(.180,1.018),
             (.228,1.029),(.278,1.022),(.346,1.014),(.401,1.003),(.434,.980),
             (.454,.950),(.485,.925),(.492,.897),(.488,.857),(.481,.773),
             (.488,.690),(.477,.592),(.481,.496),(.484,.411)]
    def throw(u,t):
        s=t*(len(profile)-1)
        i=min(int(s),len(profile)-2)
        q=s-i
        y,z=(a+(b-a)*q for a,b in zip(profile[i],profile[i+1]))
        dy,dz=(b-a for a,b in zip(profile[i],profile[i+1]))
        length=sqrt(dy*dy+dz*dz)
        wave=sin(tau*3*u+.87*t)+.37*sin(tau*7*u-t)
        r=(.008+.021*t**4)*(1.1+.68*wave)
        return (.134+.503*u+.044*t+.011*sin(12*t),y-dz*r/length,z+dy*r/length+.029*t**5*sin(u*5.))
    def stripe(a,b,color):
        patch(FAB,color,52,max(1,round(144*(b-a))),lambda u,t:throw(u,a+(b-a)*t),scale=(2,(b-a)*5.6),shade=lambda u,t:.921+.079*cos(18*u+t))
    for lo,hi,c in [(0,.788,'dfd6bb'),(.788,.803,'ba8552'),(.803,.834,'f1e6c7'),
                    (.834,.887,'688180'),(.887,.908,'f2ebdd'),(.908,.916,'b69163'),(.916,1,'ddd1b1')]:
        stripe(lo,hi,c)
    for j in range(47):
        pt=V(throw(j/46,1))
        tube((pt,pt+V((0,.002,-.018)),pt+V((rnd(-.008,.008),.004,rnd(-.073,-.052)))),[.003,.004,.0018],'dacead',FAB,6,False)


section('08  Loom | bordered wool kilim')
with place((-1.854,-.976,0)):
    box((0,0,.008),(3.153,3.431,.016),'e6d8be',.007,FAB,step=.173)
    for j in (-1,1):
        for offset,w,color in [(.066,.009,'997952'),(.084,.012,'b29972'),(.113,.043,'97a3a1'),(.149,.009,'9d825e'),(.211,.005,'baa684')]:
            box((j*(1.573-offset),0,.0164),(w,3.424-2*offset,.0012),color,mat=FAB)
            box((0,j*(1.712-offset),.0164),(3.147-2*offset,w,.0012),color,mat=FAB)
        for i in range(179):
            x=-1.543+i*.0173
            tube([(x,1.710*j,.007),(x+rnd(-.006,.006),j*rnd(1.736,1.771),.002)],.0031,'e4cfaa',FAB,5,False)


def book(p,d,col,rot,cover=None):
    w,l,h=d
    with place(p,(0,0,rot)):
        box((0,0,h*.5),(w-.004,l-.005,h-.004),'f7e9cf',.002)
        for z in (.001,h-.001):
            box((0,0,z),(w,l,.002),col,.0008)
        box((-w/2,0,h*.5),(.004,l,h),col,.001)
        if cover:
            patch(cover,'ffffff',1,1,lambda u,t:((u-.5)*w*.93,(t-.47)*l*.72,h+.0004))
            for i in range(7):
                box((w*(-.38+i*.119),l*.402,h+.0006),(w*.092,l*(.06+.027*(i%2)),.001),milk)


def cup(p,c,angle):
    with place(p,(0,0,angle)):
        vessel((0,0,0),.014,.084,'f8f5e8','dish')
        ring((0,0,.012),.078,.0019,c,POT)
        vessel((0,0,.006),.073,.046,c,'cup')
        ring((0,0,.079),.044,.0025,'e6d8be',POT)
        rod((0,0,.063),(0,0,.068),.042,'6d3920',POT,28)
        tube([(.043+.029*sin(i*pi/14),0,.047+.022*cos(i*pi/14)) for i in range(15)],.005,c,POT)


section('09  Chabudai | tea and weekend editions')
with place((-2.024,-1.15,.017)):
    for i in (-1,1):
        for j in (-1,1):
            rod((i*.674,j*.464,0),(i*.601,j*.402,.33),(.033,.059),walnut,WOOD)
        wood((i*.612,0,.274),(.066,.818,.095),'a36b3d')
        wood((0,i*.425,.274),(1.243,.055,.095),'aa7142')
    wood((0,0,.344),(1.538,1.127,.082),'cc8e55',.03,seg=5,step=.018)
    wood((0,0,.301),(1.489,1.078,.023),'875131',.011)
    book((-.483,.257,.386),(.235,.304,.038),'496269',.04,landscape)
    book((-.464,.264,.424),(.183,.257,.018),'e6b280',-.14,botanical)
    book((.161,-.204,.386),(.234,.32,.018),'b64e3d',-.29,moon)
    book((.131,-.21,.404),(.218,.311,.012),'234763',-.12,landscape)
    lathe((-.024,.247,.385),[(.001,0),(.212,0),(.225,.01),(.231,.027),(.213,.029),(.209,.013),(.001,.013)],'875737',WOOD)
    vessel((-.042,.259,.398),.136,.101,'456261','vase')
    ring((-.042,.259,.534),.039,.005,brass,MET)
    ball((-.042,.259,.534),(.036,.036,.009),'577872')
    ball((-.042,.259,.547),(.013,.013,.013),walnut)
    tube([(.017,.259,.444),(.064,.259,.462),(.092,.259,.509),(.121,.259,.529)],[.036,.031,.019,.016],'547978',POT,14)
    tube([(-.112-.081*sin(i*pi/23),.259,.464+.047*cos(i*pi/23)) for i in range(24)],.011,'735135',WOOD)
    cup((.407,.135,.386),'e7d7b9',-.6)
    cup((-.445,-.304,.386),'62898b',pi)


section('10  Dining | bent back walnut chairs')
def chair(p,angle):
    with place(p,(0,0,angle)):
        for i in (-1,1):
            for j in (-1,1):
                rod((i*.201,j*.208,.018),(i*.165,j*.168,.432),(.018,.027),walnut,WOOD)
                rod((i*.203,j*.21,.003),(i*.198,j*.205,.042),.0185,brass,MET)
            rod((i*.169,.162,.391),(i*.197,.231,.861),(.021,.018),'935630',WOOD)
            wood((i*.175,0,.37),(.041,.358,.082),walnut,.007)
            wood((0,i*.168,.379),(.351,.048,.068),walnut,.008)
        wood((0,0,.422),(.437,.425,.039),'a76943',.018,seg=4)
        box((0,-.011,.459),(.427,.412,.058),'e8d8b3',.027,FAB,seg=5)
        for i in range(-4,5):
            x=i*.041
            rod((x,.166,.447),(x,.237-.033*(i/4)**2,.73),.009,walnut,WOOD,9)
        for j in range(-4,5):
            t=j/4
            with place((t*.215,.233-.043*t*t,.785+.017*(1-t*t)),(-.145,0,-.34*t)):
                wood((0,0,0),(.059,.037,.144),'a56640',.009)
                box((0,-.019,0),(.061,.017,.092),'e6d2aa',.008,FAB)


with place((-.65,2.72,0)):
    for s in (-1,1):
        for t in (-1,1):
            wood((.531*s,.81*t,.348),(.079,.079,.696),'995736',.011)
            box((.531*s,.81*t,.022),(.082,.082,.042),brass,.004,MET)
            chair((s*(.859+.038*t),t*.485,0),-s*pi/2-.033*t)
        wood((.531*s,0,.638),(.051,1.614,.096),walnut)
        wood((0,.81*s,.638),(1.056,.051,.096),walnut)
    wood((0,0,.717),(1.271,1.923,.075),'bc724a',.027,seg=5,step=.032)
    for i in (-1,1):
        for j in (-1,1):
            x,y=.349*i,.485*j
            box((x,y,.757),(.437,.568,.004),'496078',.0015,FAB)
            box((x,y,.76),(.408,.539,.003),'f3e6c5',.001,FAB,step=.021)
            for s in (-1,1):
                box((x+s*.188,y,.762),(.006,.506,.001),'365467')
                box((x,y+s*.251,.762),(.38,.006,.001),'365467')
            vessel((x,y,.762),.023,.133,'fffae4','dish')
            ring((x,y,.781),.122,.0026,'557a84',POT)
            for t in (-.008,.008):
                rod((x-.122,y+i*.176+t,.767),(x+.119,y+i*.176+t,.767),(.003,.005),'773e24',WOOD,8)
            box((x-.061,y+i*.177,.769),(.021,.058,.015),'b7d4c2',.005,POT)


section('11  Pendant | brass and paper')
with place((-.65,2.72,1.877)):
    rod((0,0,.312),(0,0,1.156),.008,ink)
    rod((0,0,1.128),(0,0,1.173),.083,walnut,WOOD,24)
    rod((0,0,.28),(0,0,.396),.031,brass,MET,20)
    lathe((0,0,0),[(.01,.048),(.302,.003),(.323,0),(.324,.016),(.313,.029),(.272,.074),(.206,.131),(.103,.214),(.066,.262),(.036,.308),(.001,.311)],'ffdfab',LIT,48)
    ring((0,0,.006),.324,.005,brass,MET,48)
    ring((0,0,.252),.074,.006,brass,MET)
    ball((0,0,.026),(.073,.073,.06),milk,LIT,24)


def leaf(base,tip,width,curve,c):
    # Folded central rib, arched tip, and color falloff into the crown.
    a,b=V(base),V(tip)
    lateral=(b-a).cross(Z).normalized()
    def blade(u,t):
        envelope=sin(t*pi)**.78
        return a.lerp(b,t)+lateral*(2*u-1)*width*envelope+Z*(curve*sin(pi*t)-abs(u-.5)*width*.53*envelope)
    patch(LEAF,c,2,6,blade,shade=lambda u,t:(.65+.35*t)*(.81+.19*(u==.5)))


def plant(p,h,c,flower=False):
    with place(p):
        r=h*.139
        vessel((0,0,0),h*.231,r,c,'pot')
        ring((0,0,h*.213),r*.98,h*.006,brass,MET)
        rod((0,0,h*.184),(0,0,h*.204),r*.88,'523626')
        if h>1:
            for j in range(22):
                a=j*tau/22
                tube([(.75*r*cos(a),.75*r*sin(a),.02),(.966*r*cos(a),.966*r*sin(a),h*.195)],h*.0028,'e8d6b8',POT,6)
        for i in range(13 if not flower else 7):
            a=i*2.4
            k=rnd(.54,1.)
            end=V((cos(a)*(.84-k*.69),sin(a)*(.84-k*.69),k))*h
            start=V((.016*cos(a),.016*sin(a),.2))*h
            mid=start.lerp(end,.48)+Z*.061*h
            tube((start,mid,end),[h*.005,h*.003,h*.0019],'677043',MAT,6)
            for j in range(4):
                t=.25+j*.22
                base=mid.lerp(end,t)
                b=a+1.07*(-1)**j
                tip=base+V((cos(b)*.154,sin(b)*.154,.015+j*.017))*h
                leaf(base,tip,h*.047,h*.033,choice(['4d713d','78974f','98ab60','315e4e','879d5b']))
            if flower:
                for j in range(5):
                    x,y,z=end
                    ball((x+.027*h*cos(j*tau/5),y+.027*h*sin(j*tau/5),z),(.034*h,.034*h,.027*h),'fff2df',MAT,8)
                ball(end+Z*h*.022,(.018*h,)*3,'ffc15b',MAT,8)


section('12  Greenery | aralia and cosmos')
plant((-3.38,3.47,.001),1.684,'eddfc7')
plant((-3.346,-3.51,.001),1.29,'9e7354')
plant((-.65,2.711,.755),.335,'7e9b95',True)
plant((1.315,4.375,1.066),.458,'fff8df')


section('13  Kitchen | cedar shutters and serving hatch')
wood((-.30,4.509,1.025),(4.402,.524,.082),'d2965b',.015,seg=3)
wood((-.30,4.51,2.076),(4.356,.34,.092),'cd8e50',.009)
for x in (-2.401,1.802):
    wood((x,4.524,1.569),(.088,.321,1.04),'cf965a')
for x in (-2.061,-1.508):
    for s in (-1,1):
        wood((x+s*.244,4.508,1.55),(.059,.081,.959),'d79c60',.008)
        wood((x,4.508,1.55+s*.438),(.434,.081,.086),'dca463',.007)
    for i in range(10):
        with place((x,4.518,1.194+.08*i),(-.59,0,0)):
            wood((0,0,0),(.445,.026,.095),'d29a58',.006)
    ball((x+.153,4.449,1.158),(.023,.027,.023),brass,MET)
box((.18,4.665,2.021),(2.347,.059,.041),'d5cdc6',.011)
box((.18,4.665,1.994),(2.273,.053,.023),'fff8ed',.01,LIT)
wood((-.86,5.865,.467),(5.496,.665,.934),'a36941')
box((-.86,5.865,.948),(5.531,.711,.057),'f5e3c4',.013,POT)
wood((-.858,5.982,2.463),(5.5,.437,1.114),'8e5f3c')
for i in range(10):
    x=-3.323+.547*i
    for z,height,y in [(.476,.779,5.512),(2.467,1.062,5.747)]:
        wood((x,y,z),(.539,.058,height),'ca8f59',.006)
        wood((x,y-.03,z),(.451,.023,height-.108),'b47844',.007)
        wood((x,y-.045,z),(.426,.017,height-.135),'d49a5d',.006)
        ball((x+.211*(-1)**i,y-.074,z-.5*height+.099),(.019,.023,.019),brass,MET)
for i in range(23):
    for j in range(8):
        box((-3.57+i*.238+.119*(j%2),6.175,1.032+j*.116),(.235,.037,.113),choice(['e5e1d4','efebdb','e9e7d7']),.004,seg=1)


section('14  Kitchen | enamelware and utensils')
# Microwave, rice cooker, kettle, plate drying rack.
with place((.461,5.849,.977)):
    box((0,0,.192),(.606,.478,.384),'e7ded1',.029,seg=4)
    box((-.049,-.238,.197),(.458,.028,.303),'31343b',.013,MET)
    box((-.065,-.253,.197),(.365,.009,.209),'202936',.004,POT)
    box((.153,-.277,.2),(.023,.049,.256),'c7b8aa',.009,MET)
    box((.228,-.245,.296),(.092,.023,.05),'384341',.008)
    for z in (.111,.21):
        rod((.224,-.234,z),(.224,-.269,z),.03,'aa9a89',MET,18)
    for i in range(3):vessel((0,0,.387+i*.029),.082,.129,'b4c6bc','bowl')
with place((-.157,5.772,.977)):
    lathe((0,0,0),[(.001,0),(.141,0),(.178,.054),(.186,.208),(.18,.229),(.127,.269),(.001,.273)],'eae1d1')
    ring((0,0,.218),.184,.007,'667275',MET)
    box((0,-.182,.124),(.172,.024,.069),'a59888',.011,MET)
    tube([(.17*cos(pi*j/16),0,.162+.223*sin(pi*j/16)) for j in range(17)],.014,'5f544a')
for i in range(5):
    x=-1.09+.133*i
    h=rnd(.169,.326)
    rod((x,5.797,.977),(x,5.797,.977+h),.059,choice(['688e87','d6af83','ba6f46','f8ddaa']),POT,20)
    rod((x,5.797,.977+h),(x,5.797,.992+h),.062,walnut,WOOD,20)
    box((x,5.738,1.05),(.083,.012,.055),'fcf0d6',.002)
with place((1.274,5.842,.977)):
    for s in (-1,1):
        for t in (-1,1):rod((s*.341,t*.175,0),(s*.341,t*.175,.442),.011,'929b9a',MET)
        for z in (.046,.321,.451):rod((s*.341,-.175,z),(s*.341,.175,z),.009,'c4c1b9',MET)
    for z in (.046,.321):
        for j in range(10):rod((-.343,-.175+.039*j,z),(.343,-.175+.039*j,z),.006,'c4c1b9',MET,7)
    for j in range(9):
        with place((-.287+j*.047,0,.167),(.0,1.317,0)):
            vessel((0,0,0),.034,.127,choice(['dceddc','aeced1','fffcf2']),'dish')
    for i in range(5):
        vessel((-.264+i*.126,0,.331),.098,.048,choice(['f4e3cd','9aa3ab','739d9a']),'cup')
vessel((-.997,4.428,1.066),.167,.078,'56807a','cup')
for i in range(7):
    p=(-.997+rnd(-.125,.095),4.431+rnd(-.089,.067),rnd(1.311,1.423))
    rod((-.997,4.428,1.11),p,.007,walnut,WOOD)
    ball(p,(.024,.015,.042),oak_color,WOOD)
for i in range(3):
    x=.716+i*.124
    vessel((x,4.411,1.066),.145,.043,choice(['de9e53','f4e6ce','e8b590']),'vase')
    rod((x,4.411,1.197),(x,4.411,1.23),.022,ink)


section('15  Media wall | books and LPs')
def cabinet(p,length,rotation):
    with place(p,(0,0,rotation)):
        for i in (-1,1):
            for j in (-1,1):
                rod((i*(length/2-.119),j*.167,.002),(i*(length/2-.157),j*.121,.174),(.024,.034),walnut,WOOD)
        wood((0,0,.372),(length,.432,.51),walnut,.017)
        wood((0,0,.645),(length+.026,.458,.047),'cd9b67',.009)
        for i in range(4):
            x=(i-1.5)*length/4
            if i in (0,3):
                wood((x,-.233,.363),(length/4-.009,.051,.451),'c58e5a')
                for j in range(15):
                    wood((x+(j-7)*length/64,-.267,.367),(.019,.021,.418),'e2b47d',.004)
            else:
                for j in (-1,1):
                    wood((x,-.238,.37+.114*j),(length/4-.012,.055,.212),'d7a873',.007)
                    box((x,-.279,.407+.114*j),(.113,.032,.013),brass,.005,MET)


cabinet((-1.263,-4.724,0),4.435,pi)
cabinet((3.681,.293,0),2.474,-pi/2)
with place((-1.263,-4.761,0),(0,0,pi)):
    box((0,0,1.305),(1.956,.072,1.127),ink,.021)
    box((0,-.039,1.305),(1.902,.012,1.061),'26303c',.005,POT)
    box((0,-.107,.719),(.951,.132,.099),'353539',.022)
    for i in (-1,1):
        box((1.233*i,0,.89),(.251,.262,.435),iro,.011,FAB)
        for z,r in [(.806,.092),(1.018,.042)]:
            rod((1.233*i,-.137,z),(1.233*i,-.162,z),r,ink,MET,28)
    plant((-1.782,0,.67),.717,'d5c3ac')
    for i in range(3):book((1.741,0,.667+.045*i),(.242,.332,.045),choice(['c4784f','283647','efcb91']),rnd(-.15,.15))
with place((3.698,.293,.669),(0,0,-pi/2)):
    for i in range(10):
        h=rnd(.212,.322)
        x=-.915+i*.038
        box((x,0,h/2),(.035,.262,h),choice(['3b5155','e0a664','f4debc','a74530','24374a']),.004)
        for z in (h-.036,.042):box((x,-.133,z),(.028,.003,.006),brass)
    vessel((.841,0,0),.358,.138,'517875')
    vessel((.583,-.057,0),.217,.096,'efd8b0')
    plant((-.123,0,0),.526,'e5c394',True)


section('16  Terrace | azaleas and neighboring roofs')
for i in range(9):
    wood((-4.236-.163*i,-.22,-.088),(.156,6.46,.057),'c49770')
box((-7.22,0,-.834),(6.12,42,.29),'849657',mat=OUTDOOR)
box((-22,0,-4.42),(24,52,.31),'8c9c75',mat=OUTDOOR)
def spray(center,size,flower=False):
    with place(center,(rnd(-.81,.81),rnd(-pi,pi),rnd(.15,2.48))):
        patch(SAKURA if flower else MAPLE,choice(['ffffff','f2eff4','ffefef','fffbf6']),1,1,
              lambda u,t:((u-.5)*size,0,(t-.5)*size))
for i in range(27):
    y=-6+i*.53
    h=rnd(.031,.23)
    for j in range(14):
        spray((-5.94+rnd(-.39,.39),y+rnd(-.32,.32),h+rnd(-.306,.233)),rnd(.46,.83))
    for j in range(12):
        a=rnd(0,tau)
        p=(-5.64+rnd(-.24,.17),y+rnd(-.3,.3),h+rnd(-.14,.286))
        leaf(p,(p[0]+.171*cos(a),p[1]+.171*sin(a),p[2]+.11),.053,.055,choice(['668948','94ab5d','bed177']))
for x,y,z in [(-14,-8,.62),(-18,-2,.36),(-15.2,4.5,.28),(-16.7,11.5,-.11),(-18.5,18,.57),(-12.7,17,-.28)]:
    with place((x,y,z),(0,0,rnd(-.21,.21))):
        box((0,0,-2.463),(4.25,5.2,4.926),choice(['f8eacb','ecd9c7','e3edf0','ffecd9']),mat=OUTDOOR)
        roof=choice(['666e83','718697','8e675b'])
        for s in (-1,1):
            with place((1.214*s,0,.493),(0,.39*s,0)):
                box((0,0,0),(2.693,5.927,.163),roof,mat=OUTDOOR)
                for j in range(10):box(((j-4.5)*.262,0,.092),(.054,5.928,.037),'9aa4ac',mat=OUTDOOR)
            box((2.43*s,0,-.065),(.117,5.93,.164),'cfccc8',mat=OUTDOOR)
            for i in range(3):
                for z0 in (-1.12,-3.37):
                    y0=(i-1)*1.661
                    box((2.143*s,y0,z0),(.097,1.266,1.276),'cccac0',mat=OUTDOOR)
                    box((2.206*s,y0,z0),(.045,1.13,1.124),'91abba',mat=OUTDOOR)
                    box((2.239*s,y0,z0),(.035,.053,1.14),'e0ddd3',mat=OUTDOOR)
                    box((2.311*s,y0,z0+.711),(.376,1.51,.064),roof,mat=OUTDOOR)
        box((0,0,.967),(.223,5.984,.211),roof,mat=OUTDOOR)


section('17  Beyond the glass | flowering cherry')
# Rounded groups of blossoms with occasional sprays beyond the silhouette.
def cherry(p,h,pink):
    bark='73554b' if pink else '675a45'
    with place(p):
        trunk=[(0,0,0),(.052,-.167,h*.295),(-.096,-.035,h*.48),(.17,.231,h*.71)]
        tube(trunk,[.197,.127,.098,.065],bark,MAT,10)
        for j in range(12):
            a=j*2.4
            s=V(trunk[j%3+1])
            e=V((cos(a)*rnd(.97,1.91),sin(a)*rnd(1.1,2.35),h*rnd(.697,1.036)))
            mid=s.lerp(e,.48)+V((.1,-.09,-.221))
            tube([s,mid,e],[.071,.046,.019],bark,MAT,7)
            for k in range(4):
                a=rnd(0,tau)
                tip=e+V((cos(a)*.512,sin(a)*.544,rnd(-.381,.57)))
                tube([mid.lerp(e,.64),tip],[.023,.007],bark,MAT,6,False)
                for _ in range(8):
                    a=rnd(0,tau);b=rnd(-1.56,1.56)
                    petal=tip+V((cos(a)*cos(b),sin(a)*cos(b),.76*sin(b)))*rnd(.037,.44)
                    spray(petal,rnd(.596,.938),pink)
cherry((-7.712,.605,-.823),4.42,True)
cherry((-8.132,6.95,-.823),4.56,False)
cherry((-8.519,-5.661,-.823),4.12,False)
cherry((-10.93,11.96,-.823),3.29,True)

# Ridges behind the tiled roofs break up the far horizon seen through the doors.
for layer, tint in enumerate(('829383', '889bad', 'a4b3c9')):
    def ridge(u, t):
        y = (u-.5)*126
        height = (2.1 + 1.3*layer + 1.32*sin(7.6*u + layer*2.1) + .67*sin(42*u+layer)
                  + .17*sin(176*u) + .061*cos(629*u))
        return (-25.-12.*layer-4*t, y, -5+t*(height+5))
    patch(OUTDOOR, tint, 320, 2, ridge, smooth=True)


def contact():
    # Static, short-range geometric occlusion. The irradiance volume handles
    # coloured room-scale bounces and Bevy adds dynamic occlusion at runtime.
    interior = [o.data for o in scene.objects if int(o.name[:2]) < 16]
    vertices, faces = [], []
    for me in interior:
        base = len(vertices)
        vertices.extend(v.co.copy() for v in me.vertices)
        faces.extend(tuple(base + j for j in f.vertices) for f in me.polygons)
    bvh = BVHTree.FromPolygons(vertices, faces)
    del vertices, faces
    directions = []
    for i in range(48):
        z = (i+.5)/24 - 1
        r, a = sqrt(1-z*z), i*2.39996323
        directions.append(V((r*cos(a),r*sin(a),z)))
    for me in interior:
        if not me.name.endswith((MAT, WOOD, FAB, MET, POT)):
            continue
        count = len(me.vertices)
        shade = np.ones(count, dtype='f')
        for v in me.vertices:
            normal = v.normal
            origin = v.co + normal * .0015
            occluded = weight = 0.
            for d in directions:
                w = normal.dot(d)
                if w <= 0.01:
                    continue
                weight += w
                distance = bvh.ray_cast(origin,d,.47)[3]
                if distance is not None:
                    occluded += w * (1. - distance/.47)**2
            if weight:
                shade[v.index] = 1. - .855 * occluded/weight
        edges = np.empty((len(me.edges),2),dtype=np.int32)
        me.edges.foreach_get('vertices',edges.ravel())
        # Soften sampling noise over immediate neighbours, not across seams.
        total, weights = shade*2, np.full(count,2,dtype='f')
        for a,b in (edges.T,edges.T[::-1]):
            np.add.at(total,a,shade[b])
            np.add.at(weights,a,1)
        pigment = me.color_attributes['Pigment'].data
        cols = np.empty((count,4),dtype='f')
        pigment.foreach_get('color',cols.ravel())
        cols[:,:3] *= (total/weights)[:,None]
        pigment.foreach_set('color',cols.ravel())


def assemble():
    for (label,material_name),b in batches.items():
        me=bpy.data.meshes.new(label+' / '+material_name)
        me.from_pydata(b.v,[],b.f)
        me.materials.append(mats[material_name])
        me.polygons.foreach_set('use_smooth',np.asarray(b.smooth,dtype=bool))
        if material_name in (WOOD,FAB,landscape,moon,botanical,SAKURA,MAPLE):
            layer=me.uv_layers.new(name='Grain')
            indices=np.empty(len(me.loops),np.int32)
            me.loops.foreach_get('vertex_index',indices)
            layer.data.foreach_set('uv',np.asarray(b.uv,dtype=np.float32)[indices].ravel())
        cols=np.asarray(b.c,np.float32)
        channel=me.color_attributes.new(name='Pigment',domain='POINT',type='BYTE_COLOR')
        channel.data.foreach_set('color',cols.ravel())
        me.color_attributes.active_color=channel
        me.update()
        obj=bpy.data.objects.new(me.name,me)
        scene.collection.objects.link(obj)
    batches.clear()


assemble()
contact()
bpy.context.preferences.filepaths.save_version=0
bpy.ops.wm.save_as_mainfile(filepath=str(OUT/'Haru.blend'))
# Bake only geometry, PBR and vertex colors to the self-contained asset.
bpy.ops.export_scene.gltf(filepath=str(ROOT/'assets'/'room.glb'),export_format='GLB',
    export_animations=False,export_cameras=False,export_lights=False,export_yup=True,
    export_texcoords=True,export_normals=True,export_vertex_color='ACTIVE',
    export_materials='EXPORT',export_extras=False)
if '--preview' in sys.argv:
    exec((Path(__file__).parent/'room_preview.py').read_text(encoding='utf8'))
