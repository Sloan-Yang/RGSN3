"""Sakuragaoka, April • run avenue_paint.py first, then Blender 5.2 -b -t 4 -P avenue.py.
Add -- proof for a small camera study, -- study to skip the deliverables.
"""
import bpy
import sys
import random
from pathlib import Path
from math import sin, cos, pi, tau, radians, atan2, ceil
from mathutils import Vector as V
from functools import lru_cache
import numpy as np

root=Path(__file__).resolve().parents[2]
work=root/'target/bevy_art/avenue'
asset=root/'bevy_preview/assets/avenue.glb'
work.mkdir(parents=True,exist_ok=True)
asset.parent.mkdir(parents=True,exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
scene=bpy.context.scene
U=random.uniform
pick=random.choice
random.seed(492)
X,Y,Z=V((1,0,0)),V((0,1,0)),V((0,0,1))
white=(1.,1.,1.)


@lru_cache(None)
def srgb(s):
    return tuple(((v/255+.055)/1.055)**2.4 for v in bytes.fromhex(s))


def color(c):
    return srgb(c) if isinstance(c,str) else c


def tint(c,v):
    return tuple(min(1,a*v) for a in color(c))


def mix(a,b,t):
    return tuple(x*(1-t)+y*t for x,y in zip(color(a),color(b)))


def vary(c,lo=.87,hi=1.12):
    return tint(c,U(lo,hi))


def vec(a,z=0):
    return V((cos(a),sin(a),z))


images={}
materials={}
def material(name,rough=.82,metal=0.,tex=None,normal=0.,mask=False,scale=1.,two=False):
    m=bpy.data.materials.new(name)
    materials[m]=scale
    m.use_backface_culling=not(mask or two)
    nt=m.node_tree
    bs=nt.nodes.get('Principled BSDF')
    bs.inputs['Roughness'].default_value=rough
    bs.inputs['Metallic'].default_value=metal
    bs.inputs['Base Color'].default_value=(1,1,1,1)
    def node(kind,x,y):
        ob=nt.nodes.new('ShaderNode'+kind); ob.location=(x,y); return ob
    def texture(file,y,data=False):
        im=node('TexImage',-1010,y)
        if file not in images:
            images[file]=bpy.data.images.load(str(work/(file+'.png')))
            if data: images[file].colorspace_settings.name='Non-Color'
        im.image=images[file]
        return im
    if tex:
        albedo=texture(tex,460)
        nt.links.new(albedo.outputs['Color'],bs.inputs['Base Color'])
        if mask:
            gate=node('Math',-513,5); gate.operation='GREATER_THAN'; gate.inputs[1].default_value=.43
            nt.links.new(albedo.outputs['Alpha'],gate.inputs[0]); nt.links.new(gate.outputs[0],bs.inputs['Alpha'])
        if normal:
            n=node('NormalMap',-518,-270); n.inputs[0].default_value=normal
            nt.links.new(texture(tex+'_n',-290,True).outputs[0],n.inputs[1]); nt.links.new(n.outputs[0],bs.inputs['Normal'])
        if tex=='aggregate':
            split=node('SeparateColor',-538,-612)
            nt.links.new(texture(tex+'_r',-680,True).outputs[0],split.inputs[0]); nt.links.new(split.outputs[1],bs.inputs['Roughness'])
    return m


paint=material('Porcelain and oil paint',.61)
metal=material('Hot dipped steel',.43,.47)
glass=material('Window • reflected sky',.23,.21)
tile=material('Smoked kawara glaze',.5,.14)
clay=material('Kiln fired clay',.85,tex='lime',normal=.32,scale=.64)
rock=material('Andesite and concrete',.88,tex='lime',normal=.57,scale=.82)
wall=material('Lime plaster • earthen wash',.93,tex='lime',normal=.27,scale=1.27)
wood=material('Oiled Japanese cedar',.7,tex='cedar',normal=.49,scale=1.45)
road=material('Quartz aggregate • asphalt',.83,tex='aggregate',normal=.94,scale=4.3)
bark=material('Prunus • lenticelled bark',.89,tex='sakura',normal=.77)
pink=material('Petal_SomeiYoshino',.8,tex='spring',mask=True)
flower=material('Petal_Azalea',.78,tex='flowers',mask=True)
leaf=material('Leaf_Ligustrum',.77,tex='shrub',mask=True)
blade=material('Leaf_SpringTips',.68,two=True)
petal=material('Petal_Drift',.84,two=True)
signs=material('Enamel • Sakuragaoka',.53,tex='signs')
mirror=material('Convex safety glass',.19,.26,tex='mirror')


class Mesh:
    def __init__(self,mat):
        self.mat=mat
        self.v=[]; self.f=[]; self.c=[]; self.uv=[]; self.smooth=[]

    def vert(self,p,c,uv=None):
        self.v.append(tuple(p)); self.c.append((*color(c),1.))
        if uv is not None: self.uv.append(uv)
        return len(self.v)-1

    def face(self,indices,smooth=False):
        self.f.append(indices); self.smooth.append(smooth)

    def poly(self,pts,c,uv=None,cs=None):
        n=len(self.v)
        for i,p in enumerate(pts): self.vert(p,cs[i] if cs else c,uv[i] if uv else None)
        self.face(tuple(range(n,len(self.v))))

    def object(self,name,pos):
        me=bpy.data.meshes.new(name)
        me.from_pydata(self.v,[],self.f,shade_flat=False)
        me.polygons.foreach_set('use_smooth',np.array(self.smooth,dtype=bool))
        co=me.color_attributes.new(name='Color',type='BYTE_COLOR',domain='POINT')
        co.data.foreach_set('color',np.asarray(self.c,dtype=np.float32).ravel())
        me.color_attributes.active_color_index=0
        if self.uv:
            assert len(self.v)==len(self.uv),name
            uvs=me.uv_layers.new()
            ids=np.empty(len(me.loops),dtype=np.int32)
            me.loops.foreach_get('vertex_index',ids)
            uvs.data.foreach_set('uv',np.array(self.uv,dtype=np.float32)[ids].ravel())
        me.materials.append(self.mat)
        ob=bpy.data.objects.new(name,me); ob.location=pos
        scene.collection.objects.link(ob)
        return ob


parts={}
def mesh(m):
    if m not in parts: parts[m]=Mesh(m)
    return parts[m]


def finish(group,pos=(0,0,0)):
    obs=[]
    for m,data in parts.items():
        name=group if len(parts)==1 else group+' • '+m.name
        obs.append(data.object(name,pos))
    parts.clear()
    return obs


def instance(original,pos,angle,scale,label):
    for ob in original:
        child=bpy.data.objects.new(ob.name+'_'+label,ob.data)
        child.location=pos;child.rotation_euler.z=angle;child.scale=(scale,)*3
        scene.collection.objects.link(child)


# Faces with oriented texture projection. Outward normals follow u x v.
def quad(m,p,u,v,c='ffffff',atlas=None,cs=None):
    p=V(p); u=V(u); v=V(v)
    if m in (paint,metal,tile,glass):
        mesh(m).poly((p,p+u,p+u+v,p+v),c,cs=cs)
        return
    if atlas is not None:
        x,y=(atlas%2)*.5,.5-(atlas//2)*.5
        x0,y0,x1,y1=x+.002,y+.002,x+.498,y+.498
    else:
        k=materials[m]; x0=p.dot(u.normalized())/k; y0=p.dot(v.normalized())/k
        x1=x0+u.length/k; y1=y0+v.length/k
    mesh(m).poly((p,p+u,p+u+v,p+v),c,[(x0,y0),(x1,y0),(x1,y1),(x0,y1)],cs)


def box(m,p,size,c,a=0,tilt=0,axis=None):
    center=V(p)
    if axis: x,y,z=axis
    else:
        x=vec(a); y=V((-x.y,x.x,0)); z=Z
        if tilt: x,z=x*cos(tilt)+Z*sin(tilt),Z*cos(tilt)-x*sin(tilt)
    x,y,z=x*size[0],y*size[1],z*size[2]
    low=center-(x+y+z)*.5
    if m in (paint,metal,tile,glass):
        b=mesh(m); base=len(b.v)
        for t in [low,low+z]:
            for point in (t,t+x,t+x+y,t+y): b.vert(point,c)
        for face in [(3,2,1,0),(4,5,6,7),(1,5,4,0),(2,6,5,1),(3,7,6,2),(0,4,7,3)]:
            b.face(tuple(base+j for j in face))
    else:
        quad(m,low,x,z,c);quad(m,low+x,y,z,c)
        quad(m,low+x+y,-x,z,c);quad(m,low+y,-y,z,c)
        quad(m,low+z,x,y,c);quad(m,low+y,x,-y,c)


def basis(axis):
    t=Z if abs(axis.z)<.91 else Y
    u=t.cross(axis).normalized()
    return u,axis.cross(u).normalized()


def tube(m,path,radius,c,n=7,closed=False,gnarl=0):
    path=[V(p) for p in path]
    rs=radius if isinstance(radius,(tuple,list)) else [radius]*len(path)
    b=mesh(m); first=len(b.v); uv=m in (bark,rock,wood,clay)
    sides=n+int(uv); offset=0.; phase=U(0,tau) if gnarl else 0
    for k,p in enumerate(path):
        radius=rs[k]
        axis=(path[min(k+1,len(path)-1)]-path[max(k-1,0)]).normalized()
        if k==0: u,v=basis(axis)
        else:
            v=axis.cross(u).normalized(); u=v.cross(axis)
            offset+=(p-path[k-1]).length
        for j in range(sides):
            a=tau*(j%n)/n
            ridges=sin(a*5+phase+offset*.43)+.55*sin(a*3-phase+offset)+.38*sin(a*8+phase)
            q=p+(u*cos(a)+v*sin(a))*radius*(1+gnarl*ridges)
            b.vert(q,tint(c,1+gnarl*ridges*1.9) if gnarl else c, (j/n*max(.23,tau*rs[0]/1.65),offset/1.73) if uv else None)
        if k:
            for j in range(n):
                a=first+(k-1)*sides+j; d=a+1 if uv or j+1<n else a+1-n
                b.face((a,d,d+sides,a+sides),True)
    if closed:
        b.face(tuple(reversed(range(first,first+n))))
        end=first+(len(path)-1)*sides
        b.face(tuple(range(end,end+n)))


def rod(m,a,b,r,c,n=7): tube(m,[a,b],r,c,n,True)


def sign(p,u,v,i,c='ffffff'):
    quad(signs,V(p)-(u+v)*.5,u,v,c,i)


def spray(m,center,u,v,i,c):
    center=V(center)
    quad(m,center-(u+v)*.5,u,v,c,i)


def clump(p,size,axis,c,mat=leaf,count=3,variant=None):
    axis=axis.normalized()
    side,front=basis(axis)
    phase=U(0,pi)
    for i in range(count):
        a=phase+i*pi/count
        u=(cos(a)*side+sin(a)*front)*size*U(.84,1.18)
        v=(axis+(sin(a)*side-cos(a)*front)*U(-.56,.56))*size*U(.86,1.08)
        spray(mat,p,u,v,random.randrange(4) if variant is None else variant,vary(c,.8,1.04))


def bezier(points,steps):
    points=[V(p) for p in points]
    line=[]
    for i in range(len(points)-1):
        a,b,c,d=points[max(0,i-1)],points[i],points[i+1],points[min(i+2,len(points)-1)]
        for j in range(steps):
            t=j/steps
            line.append(b+((c-a)+(a*2-b*5+c*4-d+(b*3-a-c*3+d)*t)*t)*(.5*t))
    return line+[points[-1]]


def cherry():
    # Each scaffold is set by hand to silhouette a particular gap or bend over the lane.
    pos=(2.64,1.72,0)
    clusters=[]
    blossom=[]
    trunk=[(.09,.04,-.1),(.09,.02,.56),(.015,0,1.06),(-.07,-.05,1.56),(-.05,-.11,1.94),(-.19,-.05,2.34),(-.26,.05,2.63),(-.13,.19,3.13),(-.22,.14,3.50),(-.13,.24,4.01),(.11,.24,4.59),(.12,.29,5.32),(.38,.59,6.23)]
    def limb(points,radii,sides,step=2):
        path=bezier(points,step)
        r=np.interp(np.linspace(0,len(points)-1,len(path)),np.arange(len(points)),radii)
        tube(bark,path,r.tolist(),vary('f6e7d5'),sides,False,.105 if sides>8 else .064)
    limb(trunk,[.58,.451,.395,.35,.339,.354,.36,.318,.273,.218,.182,.142,.04],26,3)
    for i in range(8):
        a=tau*i/8
        limb([vec(a)*.609-Z*.1,vec(a)*.494+Z*.12,vec(a)*.377+Z*.27,vec(a)*.23+Z*.82],[.05,.105,.17,.16],9)
    arms=[
        (2,.21,[(-.42,-.09,2.23),(-.94,-.21,2.53),(-1.63,-.26,2.66),(-2.21,-.03,2.87),(-2.66,.36,2.95),(-3.16,.55,3.26),(-3.78,.63,3.54)]),
        (2,.17,[(.39,.27,2.35),(.89,.52,2.44),(1.44,1.01,2.73),(2.66,1.51,3.31),(3.05,1.66,3.83)]),
        (3,.19,[(-.26,.63,2.88),(-.58,1.28,2.97),(-1.31,1.98,3.17),(-1.93,2.57,3.23),(-2.29,3.07,3.69),(-2.48,3.41,4.21)]),
        (3,.20,[(-.58,-.54,2.86),(-.91,-1.11,2.98),(-1.48,-1.39,3.23),(-1.84,-2.13,3.64),(-2.44,-2.41,4.03),(-3.21,-2.58,4.09)]),
        (4,.185,[(.51,-.41,3.18),(1.19,-.82,3.32),(1.81,-1.35,3.84),(2.29,-2.32,4.31),(3.01,-2.71,4.52)]),
        (5,.157,[(-.86,.16,3.68),(-1.29,.11,4.13),(-1.88,.42,4.39),(-2.31,1.03,4.49),(-3.13,1.59,5.42)]),
        (5,.139,[(.51,.91,3.85),(.51,1.69,4.39),(.83,2.17,4.56),(1.38,2.65,5.27)]),
        (6,.153,[(-.09,-.44,4.06),(-.54,-1.09,4.74),(-1.04,-1.68,5.44),(-.93,-2.26,5.97)]),
        (7,.143,[(.71,.41,4.71),(1.27,.59,5.21),(2.43,.83,5.87)]),
        (7,.127,[(-.23,1.02,5.08),(-.58,1.73,5.76),(-.95,1.98,6.53)]),
        (8,.11,[(-.22,-.34,5.72),(-.87,-.44,6.16),(-1.52,-.82,6.54)])]
    for idx,(start,r,points) in enumerate(arms):
        path=[V(trunk[start+3])]+[V(p) for p in points]
        limb(path,[r*(1-i/(len(path)-.37))**.9 for i in range(len(path))],13)
        for j in range(1,len(path)):
            axis=(path[j]-path[j-1]).normalized()
            side=axis.cross(Z).normalized()
            base=path[j-1].lerp(path[j],U(.74,.98))
            direction=(axis*.43+side*(1 if j%2 else -1)+Z*U(.18,1.06)).normalized()
            if j==len(path)-1: direction=(direction+axis*1.57).normalized()
            end=base+direction*U(1.08,1.75)
            hook=base.lerp(end,.48)+Z*U(-.18,.11)+axis*U(-.23,.24)
            joint=hook.lerp(end,.55)+side*U(-.21,.21)
            limb([base,hook,joint,end],[.08,.057,.039,.012],8)
            for k,rootpoint in enumerate([hook,joint,end,end]):
                shoot=(vec(U(0,tau),U(-.32,.85))+direction*.76).normalized()
                tip=rootpoint+shoot*U(.56,1.22)
                tip.z=max(tip.z,2.91)
                elbow=rootpoint.lerp(tip,.57)+vec(U(0,tau),U(-1,1))*.12
                tube(bark,[rootpoint,elbow,tip],[.028,.019,.005],vary('eed8c8'),6)
                shade=pick(['fff6f3','ffecf7','fff6fc','fbdcec','ffebf0','ffd2e1'])
                clusters.append((tip,shoot,shade))
                for n in range(3):
                    a=tau*n/3+U(0,1)
                    origin=elbow if not n else tip
                    direction2=vec(a,U(-.7,1.35)).normalized()
                    ctr=origin+direction2*U(.17,.47)
                    tube(bark,[origin,ctr],[.013,.003],vary('eed0bf'),4)
                    blossom.append((ctr,direction2,U(.61,.89),shade))
                if tip.z<4.3 and U(0,1)<.5:
                    q=tip+shoot*.24
                    heel=q+shoot*.16-Z*min(.83,max(.19,tip.z-2.66))
                    tube(bark,[tip,q,heel],[.014,.008,.004],'edc2b7',5)
                    for k in range(3):
                        ctr=q.lerp(heel,k*.5)+vec(U(0,tau))*.115
                        blossom.append((ctr,(heel-q).normalized(),U(.49,.71),'fff5f4'))
    tree=finish('Kusunoki Lane • old cherry',pos)
    for p,d,size,c in blossom:
        clump(p,size,d,c,pink,3)
        if p.z<3.97:
            for j in range(5):
                a=U(0,tau)
                v=vec(a,U(-.7,.16))*size*.35
                u,t=basis(vec(a,U(-1,.3)).normalized())
                w=U(.042,.08)
                spray(flower,p+v,u*w,t*w,3,c)
    tree.append(parts.pop(pink).object('LOD0_Somei',pos))
    tree+=finish('Yoshino • star clusters',pos)
    for p,d,c in clusters:
        clump(p,U(1.31,1.69),d,c,pink,3,pick([0,2]))
    tree+=finish('LOD1_Somei',pos)
    for ob in tree: ob.scale=(.98,.98,1.148)
    for i,(x,y,angle,s) in enumerate([(5.16,10.86,2.09,.91),(-6.42,19.12,1.04,.82),(4.62,25.3,.14,.94),(4.36,37.8,1.16,.74),(-4.34,41,2.9,.88),(3.31,-8.65,1.14,.82)]):
        instance(tree,(x,y,0),angle,s,'A'+str(i))


def green_tree():
    pos=(-5.62,7.42,0)
    centers=[]
    trunk=[(0,0,-.2),(.04,.08,.8),(.25,0,1.64),(.37,.24,2.65),(.24,.36,3.26),(.26,.59,4.28),(-.17,.48,5.28)]
    tube(bark,trunk,[.27,.23,.21,.17,.119,.083,.05],'c7c7ad',13,False,.08)
    for j in range(14):
        a=j*2.4
        base=V(trunk[2+j//3])
        tip=base+vec(a,U(.18,.7))*U(1.43,2.61)
        elbow=base.lerp(tip,.43)+vec(a+pi/2,-1.2)*.2
        tube(bark,[base,elbow,tip],[.09,.062,.02],'cac3b1',7)
        for i in range(7):
            d=vec(a+U(-1.54,1.54),U(.12,.89))
            p=elbow.lerp(tip,U(.4,1))
            q=p+d*U(.37,.96)
            q.z=max(2.34,q.z)
            tube(bark,[p,q],[.035,.006],'bfb49b',5)
            centers.append((q,d,pick(['678c68','739c7e','afcb85','8fc79b','9db488','74af88'])))
    tree=finish('Garden maples',pos)
    for p,d,c in centers:
        for j in range(6):
            v=vec(j*1.05,U(-.4,.88))
            clump(p+v*U(.16,.45),U(.63,.94),v,c,leaf,3)
    tree+=finish('LOD0_Kaede',pos)
    for p,d,c in centers:
        clump(p,1.44,d,c,leaf,4,2)
    tree+=finish('LOD1_Kaede',pos)
    for ob in tree: ob.scale=(.76,.76,.74)
    for i,(x,y,s) in enumerate([(-5.99,-3.15,.74),(-6.69,10.6,.74),(5.2,5.5,.75),(-7.16,17.44,.77),(4.45,19.36,.9),(6.7,21.55,1.33),(-5.51,27.5,.78),(-6.53,30.2,1.12),(6.55,30.91,.84),(3.91,46,.77),(-4.35,50,1.3),(2.2,59,1.56),(-2.6,61,1.21)]):
        instance(tree,(x,y,0),U(0,tau),s,'B'+str(i))


def street():
    # Wide tonal variation on the tarmac lives on the mesh, fine aggregate in tileable PBR.
    b=mesh(road)
    xs=[-2.32,-2.15,-2.05,-1.94,-1.78,-1.53,-1.12,-.65,-.27,.22,.68,1.1,1.45,1.62,1.79,1.91,2.01,2.2]
    for iy in range(140):
        y=-19+iy*.59
        for ix,x in enumerate(xs):
            k=min(x+2.15,1.98-x)
            c=mix('8e8078','ffffff',min(1,max(0,k*2.95)))
            c=tint(c,.88+.09*sin(y*1.54+x*2.65)+.064*sin(y*.72-x*3.72))
            b.vert((x,y,0),vary(c,.9,1.1),(x/4.3,y/4.3))
            if iy and ix:
                i=len(b.v)-1; w=len(xs)
                b.face((i-w-1,i-w,i,i-1))
    for y in (14.53,34.15):
        for s,x in [(-1,-2.16),(1,2.09)]:
            quad(road,(x if s>0 else x-16,y-2.22,-.007),X*16,Y*4.44)
            for j in range(6):
                box(paint,(x+.57*s,y-1.62+j*.64,.002),(.79,.275,.004),'d1c9b8')
    for side,x in [(-1,-2.082),(1,1.881)]:
        for i in range(-19,97):
            y=i*.607
            if min(abs(y-14.53),abs(y-34.15))<2.2: continue
            grate=i in [-8,-2,11,18,29,43,68]
            box(rock,(x,y,-.032),(.312,.598,.076),vary('c4bdb4',.72,1.04))
            if grate:
                box(metal,(x,y,.008),(.269,.526,.005),'473f3a')
                for j in range(15): box(metal,(x,y-.24+j*.034,.015),(.25,.011,.013),'878784')
                for j in [-1,0,1]: box(metal,(x+j*.121,y,.016),(.012,.517,.014),'999791')
            elif y<23:
                for d in [-1,1]:
                    box(paint,(x,y+.235*d,.006),(.102,.021,.002),'5c5654')
            box(rock,(x+side*.215,y,.017),(.132,.603,.105),vary('c4b4a6'))
        # Thin hand-painted edge stripe alongside only the plaster side.
        if side==-1:
            for i in range(538):
                y=-11+i*.114
                if min(abs(y-14.53),abs(y-34.15))<2.48 or abs(y-3.8)<1.07: continue
                w=U(.079,.094)
                quad(paint,(-1.878+U(-.004,.004),y,.001),X*w,Y*.114,vary('e7dfcf',.68,.99))
    for y in [11.72,17.28,31.11,37.01]:
        box(paint,(-.27,y,.001),(2.82,.162,.002),'e1dcd4')
    finish('Sakuragaoka • side streets')
    # Cast iron district lid with raised concentric rims, drainage slots and a sakura emblem.
    for x,y in [(-1.12,-.54),(.76,8.47),(-.51,21.7)]:
        p=V((x,y,0))
        for j,(r,c) in enumerate([(.344,'4a4543'),(.324,'8a8178'),(.314,'4c4849'),(.28,'736c66'),(.25,'4a4949'),(.143,'827972'),(.133,'474649')]):
            rod(metal,p-Z*.02,p+Z*(.003+.00062*j),r,c,48)
        for r,n,w in [(.298,34,.033),(.221,29,.021),(.179,22,.026)]:
            for j in range(n):
                a=tau*j/n
                box(metal,p+vec(a)*r+Z*.008,(.019,w,.005),'716c68',a+.31)
        for j in range(5):
            a=tau*j/5
            for d in [-1,1]:
                u=vec(a+d*.25)
                rod(metal,p+Z*.011,p+u*.107+Z*.011,[.006,.021],'9c8778',6)
    finish('Ward crest • ironwork')
    # Wind sweeps the fallen petals into long loose drifts around storm drains.
    b=mesh(petal)
    for i in range(7860):
        if i<5200:
            y=pick([1.05,1.65,3.77,6.61,10.27,-2.7,18.96])+random.gauss(0,1.14)
            s=1 if U(0,1)<.89 and y<15 else -1
            gutter=1.94 if s==1 else 2.13
            x=s*(gutter-abs(random.gauss(0,U(.125,.62))))+.064*sin(y*3)
        else:
            x=U(-2.1,1.97)
            y=U(-4.9,21.31)
        z=.022 if x>1.722 or x<-1.922 else .0032
        p=V((x,y,z+U(.0005,.007)))
        a=U(0,tau)
        u=vec(a,U(-.17,.19))*U(.021,.037)
        v=vec(a+pi/2)*U(.006,.013)
        c=vary(pick(['fffbf0','ffdfe3','f7c0cf','ef94ab','ffeff3']),.76,1)
        b.poly((p-u*.4,p+u*.06-v,p+u*.52-v*.64,p+u*.55+v*.55,p+v),c)
    finish('April • scattered petals')


def leaves(p,c,scale=1,number=7):
    b=mesh(blade)
    for j in range(number):
        a=U(0,tau)
        u=vec(a,U(.03,1.4))*scale*U(.044,.13)
        v=vec(a+pi/2,U(-.31,.37))*u.length*.17
        mid=p+u*.47
        tip=p+u
        top=mid+Z*u.length*.112
        col=vary(c,.6,1.22)
        b.poly((p,mid-v,tip,top),col)
        b.poly((p,top,tip,mid+v),tint(col,.76))


def hedge():
    for j,(start,end) in enumerate([(-12,9.86),(17,25.55),(26.68,31.6)]):
        height=[1.03,.87,1.26][j]
        length=end-start
        mid=(end+start)*.5
        box(rock,(2.62,mid,.046),(1.12,length,.152),'7a6248')
        box(paint,(2.66,mid,height*.49),(.82,length-.04,height*.79),'25452c')
        for k in range(int(length/.31)):
            y=start+.157+k*.31
            box(clay,(2.089,y,.124),(.13,.305,.115),vary('aa7052'))
            box(clay,(2.083,y,.194),(.148,.306,.042),vary('e1aa83'))
        for i in range(round(length*7)):
            y=start+.05+i/7
            h=height+.044*sin(y*3.8)+.049*sin(y*1.64)
            near=-3.7<y<11
            for k in range(7 if near else 4):
                t=k/6 if near else k/3
                x=2.176+U(-.1,.057)
                p=V((x,y+U(-.09,.09),.19+(h-.18)*t))
                c=mix('387064','91c392',t)
                clump(p,U(.27,.42) if near else .49,V((U(-.74,-.07),U(-.32,.32),1)),c,leaf,2)
                if near and k%2: leaves(p-X*.12,pick(['418448','497e41','5a964f','789d52']),.9,5)
                if U(0,1)<(.1 if k>3 else .032):
                    spray(flower,p-X*.17,Y*.188,Z*.14-X*.059,pick([0,2,2,1]),'fff9f9')
            for d in range(4):
                p=V((2.21+d*.212,y+U(-.11,.11),h+U(-.092,.085)))
                clump(p,U(.32,.57),vec(U(0,tau),1),'a7c786',leaf,2)
                if near and d<2: leaves(p+Z*.08,'89b74b')
            if U(0,1)<.92:
                p=V((2.007,y,.178+U(-.043,.048)))
                clump(p,.203,V((-.25,.18,1)),'a4d37d',leaf,2)
                if U(0,1)<.61:
                    t=pick([1,1,2,2,0])
                    w=U(.09,.158)
                    spray(flower,p-X*.049+Z*.031,Y*w,Z*w-X*.08,t,'fff8e8')
                    spray(flower,p-X*.05+Z*.054,(X+Y)*w*.72,(-X+Y+Z)*w*.61,t,'fffaf5')
        state=random.getstate()
        for y in [start,end]:
            for k in range(7):
                for i in range(6):
                    p=V((2.197+i*.158,y+U(-.08,.08),.218+(height-.18)*k/6))
                    clump(p,U(.32,.47),vec(U(0,tau),1),'94bf8e',leaf,3)
        random.setstate(state)
        finish('Ligustrum • hedge '+str(j))
    for i in range(284):
        y=U(-6.4,22)
        if abs(y-14.53)<2.81 or abs(y-4.66)<1.43: continue
        p=V((pick([-2.18,2.014]),y,.042))
        leaves(p,pick(['7f953a','899c4c','547739']),U(.5,1),6)
    finish('Verge • shoots')


def kawara(x,y,z,width,length,rise,hero=True):
    # Row of convex glazed verge tiles with rounded tomoe ends.
    angle=atan2(rise,width*.5)
    step=.182 if hero else .257
    for side in (-1,1):
        eave=V((x+side*width*.5,y-length*.5,z))
        crest=V((x,y-length*.5,z+rise))
        box(wood if hero else paint,(x+side*width*.25,y,z+rise*.5-.064),(width*.5/cos(angle),length,.11),'966f5c' if hero else '4a4040',tilt=-side*angle)
        box(tile,(x+side*width*.25,y,z+rise*.5),(width*.5/cos(angle)+.046,length,.066),'5f6066',tilt=-side*angle)
        for i in range(round(length/step)):
            offset=Y*((i+.5)*step)+Z*.036
            p=eave+offset+X*.037*side
            rod(tile,p,crest+offset,.055,vary('54596a'),9 if hero else 6)
            if hero and side>0:
                rod(tile,p+X*.006,p+X*.019,.047,'808087',8)
                rod(tile,p+X*.019,p+X*.022,.029,'52525c',7)
    rod(tile,(x,y-length*.5-.04,z+rise+.085),(x,y+length*.5+.04,z+rise+.085),.094,'4a515c',11)


def plaster(y1,y2,height,x=-2.62):
    mid=(y1+y2)*.5
    length=y2-y1
    box(rock,(x,mid,.314),(.31,length,.69),'766b60')
    for row in range(3):
        y=y1
        while y<y2-.013:
            length2=min(U(.34,.711),y2-y)
            if length2<.2: length2=y2-y
            w=length2-.012
            h=.197; bottom=.083+.206*row
            c=vary(pick(['928a7e','9c9482','a19d95','a6a49b','8e8980']))
            p=V((x+.164,y+.006,bottom))
            b=mesh(rock)
            profile=[(0,.11),(.049,0),(.918,0),(1,.12),(1,.88),(.91,1),(.08,1),(0,.87)]
            ring=[]
            for a,t in profile:
                ring.append(p+Y*(a*w)+Z*(t*h)+X*U(-.008,.002))
            inner=[q.lerp(p+Y*w*.5+Z*h*.5,U(.08,.18))+X*U(.014,.036) for q in ring]
            for k in range(8):
                pts=[ring[k-1],ring[k],inner[k],inner[k-1]]
                b.poly(pts,tint(c,.83),[(q.y,q.z) for q in pts])
            b.poly(inner,c,[(q.y,q.z) for q in inner])
            y+=length2
    box(rock,(x,mid,.712),(.373,length,.076),'c3b8a4')
    box(wall,(x-.024,mid,(height+.73)*.5),(.306,length,height-.73),'f3e3c9')
    b=mesh(wall)
    n=ceil(length/.12)
    for iy in range(n+1):
        y=y1+iy*length/n
        s=.053*sin(y*3.7)+.023*sin(y*10)
        for j,(z,c) in enumerate([(.742,'968778'),(.837+s*.3,'c8b495'),(1.07+s,'f3e3c9'),(1.33+s,'fff2d5'),(height-.24,'fff7e0'),(height-.1,'eddec6'),(height-.062,'9f9283')]):
            i=b.vert((x+.133,y,z),vary(c,.96,1.025),(y/1.47,z/1.47))
            if iy and j:b.face((i-8,i-1,i,i-7))
    for dz,w,h,c in [(-.095,.388,.086,'f3dfbf'),(-.033,.421,.04,'9f8c74'),(.019,.517,.088,'f1e1c8')]:
        box(wall,(x,mid,height+dz),(w,length+.014,h),c)
    kawara(x,mid,height+.112,.72,length+.126,.14)


def gate():
    plaster(-10,2.9,1.97)
    plaster(5.42,12.16,1.97)
    y=4.16
    for j in range(4):
        box(rock,(-2.414-j*.309,y,.051+.049*j),(.327,2.51,.098+j*.062),'c5bba9')
    for s in [-1,1]:
        a=y+s*1.176
        box(rock,(-2.654,a,.269),(.44,.38,.548),'b5ab98')
        box(wood,(-2.66,a,1.577),(.33,.27,2.19),'976a48')
        box(wood,(-2.654,a,2.398),(.89,.296,.128),'a77c56')
        for z in [.56,2.18]: box(metal,(-2.65,a,z),(.369,.294,.068),'584e43')
        for k in range(4):
            box(wood,(-2.914,y+s*(.265+k*.25),1.249),(.09,.244,2.09),vary('ba966d'))
        box(wood,(-2.82,y+s*.533,1.449),(.113,1.04,1.62),'7b6753')
        for j in range(12):
            box(wood,(-2.742,y+s*(.057+j*.081),1.476),(.054,.043,1.406),vary('dca471'))
        for j in range(5):
            box(wood,(-2.713,y+s*(.106+j*.19),.524),(.054,.174,.431),vary('c68a5e'))
        for z in [.291,.762,1.691,2.173]:
            box(wood,(-2.697,y+s*.536,z),(.106,1.047,.092),'c58f62')
        for t in [.029,.997]:
            box(wood,(-2.683,y+s*t,1.257),(.123,.067,2.031),'dfa774')
        rod(metal,(-2.618,y+s*.133,1.05),(-2.618,y+s*.133,1.379),.021,'443730')
    box(wood,(-2.655,y,2.315),(.47,2.94,.223),'be845a')
    for i in range(13):
        box(wood,(-2.618,y+(i-6)*.245,2.51),(1.471,.097,.12),'dfa778')
    kawara(-2.635,y,2.636,1.646,3.341,.341)
    box(paint,(-2.425,2.955,1.443),(.042,.272,.224),'564e42')
    sign((-2.398,2.955,1.443),Y*.26,Z*.209,2)
    # Vermilion postbox visible from along the street.
    box(paint,(-2.312,2.604,1.052),(.246,.39,.368),'a82e2d')
    box(paint,(-2.282,2.604,1.269),(.329,.459,.084),'cb3a2c',tilt=-.143)
    box(metal,(-2.177,2.604,1.148),(.039,.344,.056),'432d2c')
    sign((-2.184,2.604,.987),Y*.198,Z*.185,3)
    box(paint,(-2.479,1.846,1.537),(.027,.232,.279),'376160')
    sign((-2.463,1.846,1.537),Y*.22,Z*.27,0)
    finish('Fujiwara • tiled gate')
    for i,(y,h) in enumerate([(.32,.34),(.74,.21),(.99,.164),(5.68,.25),(6.04,.312),(6.41,.19),(7.22,.36)]):
        p=V((-2.244,y,.084))
        tube(clay,[p,p+Z*.025,p+Z*(h-.034),p+Z*h],[h*.33,h*.34,h*.49,h*.54],vary('cc7959'),14,True)
        rod(clay,p+Z*(h-.037),p+Z*(h+.006),h*.551,'de9677',17)
        rod(rock,p+Z*h,p+Z*(h+.01),h*.475,'514135',12)
        for k in range(8):
            q=p+Z*h+vec(k*.772,U(.46,1.34))*h*.46
            clump(q,h*.88,(q-p).normalized(),'95c386',leaf,2)
            spray(flower,q+Z*(h*.54)+X*.029-Y*.05,(Y+X)*h*.49,(Z-X*.27)*h*.59,(i+1)%3,'ffffff')
    finish('Porch • terracotta')


def brick_wall(x,y1,y2,h,return_at_end=False):
    mid=(y1+y2)*.5
    length=y2-y1
    box(rock,(x,mid,h/2),(.18,length,h),'78574e')
    box(rock,(x,mid,.109),(.24,length,.22),'a9988a')
    for k in range(round((h-.21)/.103)):
        y=y1
        while y<y2-.01:
            t=min(.302 if k%2==0 or y>y1 else .151,y2-y)
            c=vary(pick(['ac6955','9b6353','b67a62','ad725a','995e4f']))
            p=V((x-.095,y+.005,.22+k*.103))
            quad(clay,p+Y*(t-.01),-Y*(t-.01),Z*.094,c)
            quad(clay,p+Z*.094,X*.011,Y*(t-.01),tint(c,1.12))
            y+=t
    box(clay,(x,mid,h+.044),(.262,length+.017,.086),'8e6456')
    for i in range(ceil(length/2.94)+1):
        y=y1+length*i/ceil(length/2.94)
        box(clay,(x,y,h*.52),(.288,.266,h*1.04),'a97460')
        box(rock,(x,y,h+.117),(.352,.337,.106),'a28e7e')
    if return_at_end:
        box(rock,(x-.89,y2,.863),(1.74,.173,1.732),'805647')
        for k in range(14):
            for i in range(7):
                box(clay,(x-(i+.48)*.254,y2,.097+k*.123),(.249,.199,.115),vary('ae7966'))
        box(rock,(x-.89,y2,1.78),(1.875,.269,.069),'bea18b')


def boundaries():
    brick_wall(3.94,-10.6,9.96,1.818,True)
    brick_wall(2.218,9.96,12.26,1.714)
    brick_wall(3.64,16.97,25.67,1.65)
    finish('Earthen garden walls')
    for s in [-1,1]:
        x=s*2.588
        for y0,y1 in [(16.93,23.36),(26.42,31.82),(36.54,58.18)]:
            if s==1 and y0<25:continue
            m=(y1+y0)*.5;length=y1-y0
            box(rock,(x,m,.406),(.254,length,.827),'bab3a8')
            for i in range(8):
                box(wood,(x,m,.878+i*.097),(.148,length,.073),'956352')
            for i in range(round(length/1.7)+1):
                box(rock,(x,y0+length*i/round(length/1.7),.824),(.316,.296,1.689),'c2b7a6')
            box(rock,(x,m,1.676),(.296,length+.167,.085),'b1a69a')
        box(rock,(s*7.34,1.01,-.143),(10.444,22.43,.205),'b3a899')
        for y0,y1 in [(16.79,31.97),(36.4,61.4)]:
            box(rock,(s*7.34,(y1+y0)*.5,-.107),(10.46,y1-y0,.21),'a3937b')
    finish('Side yards')


def house(style,x,y,direction):
    # Local +X is the street elevation. Sliding sashes also wrap around the gable ends.
    name,facade,roof,trim,eave=[('Kobayashi','f4e6ca','3f5361','72523f',5.99),('Aoki','f7edde','477077','5f5046',5.48),('Nishida','e9c3a1','694b46','6b4c3c',6.32),('Murata','e4e4d7','455064','524d50',5.77)][style]
    w,l=6.21,6.76
    ridge=eave+[1.43,1.01,1.38,1.82][style]
    box(wall,(-w*.5,0,eave*.5-.044),(w,l,eave+.088),facade)
    box(rock,(-w*.5,0,.245),(w+.113,l+.106,.51),'a6a092')
    for level in [.532,eave*.482,eave-.217]:
        box(paint,(-w*.5,0,level),(w+.1,l+.12,.128),trim)
    for side in [-1,1]:
        for dy in [l/2,-l/2]:
            box(paint,(-w/2+w/2*side,dy,eave*.5),(.114,.113,eave),trim)
        a=atan2(ridge-eave,w*.5)
        box(paint,(-w*.5+side*w*.25,0,(eave+ridge)/2),((w*.5+1.14)/cos(a),l+1.47,.244),trim,tilt=-side*a)
        box(tile,(-w*.5+side*w*.25,0,(eave+ridge)/2+.153),((w*.5+1.21)/cos(a),l+1.56,.108),roof,tilt=-side*a)
        for j in range(13):
            t=j*.313
            box(tile,(-w*.5+side*t,0,ridge+.221-t*(ridge-eave)*2/w),(.072,l+1.62,.067),vary(roof,.72,1.0),tilt=-side*a)
        for j in range(28):
            p=V((-w*.5,-3.989+.294*j,ridge+.231))
            q=p+X*side*(w/2+.55)-Z*((ridge-eave)*(1+1.1/w))
            rod(tile,p,q,.057,vary(roof,.87,1.25),6)
        gable=[V((-w,l*.5*side,eave)),V((0,l*.5*side,eave)),V((-w*.5,l*.5*side,ridge))]
        if side>0: gable.reverse()
        mesh(wall).poly(gable,facade,[(v.x,v.z) for v in gable])
        for j in range(6):
            box(paint,(-w*.5,side*(l*.5+.014),eave+.151+j*.061),(.812,.113,.038),trim)
        box(paint,(-w*.5,side*(l*.5+.024),eave-.028),(w+.174,.15,.174),trim)
        box(paint,(-w*.5+side*(w*.5+.567),0,eave-.249),(.15,l+1.51,.15),trim)
        tube(paint,[(.579,side*3.003,eave-.236),(.569,side*3.003,eave-.45),(.093,side*3.003,eave-.65),(.091,side*3.003,.24),(.193,side*3.003,.14)],.05,trim,8)
    rod(tile,(-w/2,-4.27,ridge+.305),(-w/2,4.27,ridge+.305),.126,roof,9)
    for level in range(2):
        for axis in [0,1,-1]:
            n=vec(axis*pi/2)
            u=Z.cross(n)
            center=(n*(l/2)-X*(w*.5)) if axis else V((0,0,0))
            for side in [-1,1]:
                panes=3 if axis==0 and side==1 else 2
                span=panes*.741
                h=1.64 if level and not axis else 1.37
                origin=center+u*(side*1.507)+Z*(1.831+level*eave*.467)
                def frame(x,y,z,a,b,c,m,col):
                    box(m,origin+n*x+u*y+Z*z,(a,b,c),col,axis*pi*.5)
                frame(.028,0,0,.074,span+.166,h+.174,paint,trim)
                for j in range(panes):
                    offset=(j-(panes-1)*.5)*.741
                    glazing=pick(['728690','91a3ab','7f929b','577182','b6bfc4'])
                    p=origin+n*.074+u*(offset-.343)-Z*h*.5
                    quad(glass,p,u*.686,Z*h,glazing,cs=[tint(glazing,.41),tint(glazing,.46),tint(glazing,1.43),tint(glazing,1.19)])
                    for k in [-1,1]:
                        frame(.087,offset+k*.352,0,.068,.044,h+.024,paint,trim)
                frame(.108,0,-.241,.034,span,.033,paint,trim)
                frame(.167,0,h*.5+.097,.366,span+.323,.08,paint,trim)
                frame(.111,0,-h*.5-.064,.225,span+.192,.069,paint,'cdc4b6')
                if not axis and level:
                    frame(.367,0,-1.04,.87,span+.428,.168,paint,trim)
                    frame(.756,0,-.506,.073,span+.43,.087,metal,'67615e')
                    frame(.756,0,-.103,.081,span+.43,.062,metal,'87807b')
                    for j in range(panes*5+2):
                        frame(.751,(span+.36)*(j/(panes*5+1)-.5),-.568,.034,.038,.927,metal,'706760')
                    for k in [-1,1]:
                        frame(.411,k*(span*.5+.193),-.103,.74,.057,.056,metal,'87807b')
                        frame(.396,k*(span*.5+.193),-.566,.73,.047,.891,paint,trim)
    # Condenser, reinforcing bands and television aerial.
    box(paint,(.253,1.773,.61),(.458,.961,.663),'d6d1c3')
    rod(paint,(.472,1.682,.61),(.507,1.682,.61),.266,'76716b',19)
    for j in range(11): box(paint,(.518,1.682,.35+j*.05),(.04,.512,.026),'c7c7b9')
    if style!=1:
        top=V((-3.14,.71,ridge+1.74))
        rod(metal,top-Z*1.566,top,.029,'6a6563')
        rod(metal,top-Y*.711,top+Y*.711,.018,'868589')
        for j in range(8):
            p=top+Y*(j*.171-.61)
            rod(metal,p-X*.26,p+X*.26,.013,'646365',5)
    obs=finish(name,(x,y,0))
    for ob in obs: ob.rotation_euler.z=direction
    return obs


def neighborhood():
    homes=[house(0,-8.58,1.196,0),house(1,6.08,-.69,pi),house(2,6.15,8.19,pi),house(3,-9.29,8.61,0)]
    for i,(index,x,y,scale) in enumerate([(0,-5.04,-7.74,1),(1,-7.85,20.83,.97),(3,7.37,20.35,.81),(0,6.65,27.94,.98),(2,-6.18,28.05,.81),(0,-5.81,40.68,.92),(2,5.71,40.56,.95),(1,4.72,49.22,1.03),(3,-5.91,49.08,1),(2,-5.81,57.04,1.03),(1,4.78,56.99,.94)]):
        instance(homes[index],(x,y,0),pi if x>0 else 0,scale,'H'+str(i))
    # Staggered skyline seen across the small cross streets.
    for x,y,h in [(-27,17,5),(25,22,4),(-28,31,4),(28,43,5),(-7,79,4),(9,77,4)]:
        c=pick(['dcc4aa','ced5d4','ebd3ae','d3cfc8'])
        box(wall,(x,y,h*1.48),(10,8,h*2.96),c)
        for level in range(h):
            z=level*2.96+1.791
            for j in range(4):
                box(glass,(x-3.78+2.52*j,y-4.063,z),(1.932,.076,1.784),'708294')
                box(paint,(x-3.78+2.52*j,y-4.111,z),(.074,.091,1.873),'d6cdbd')
            box(paint,(x,y-4.52,z-.94),(10.403,1.16,.212),'cdc5b9')
            box(paint,(x,y-5.02,z-.45),(10.391,.154,.876),c)
            box(metal,(x,y-5.02,z+.032),(10.494,.123,.119),'58646a')
        box(rock,(x,y,h*2.96),(10.416,8.32,.27),'a8a9a6')
        box(wall,(x+1.82,y,h*2.96+.99),(3.72,3.47,2.041),c)
    box(wall,(0,59.81,.91),(12.9,.37,1.859),'e8d7bd')
    box(rock,(0,59.79,.29),(12.96,.471,.66),'8f8d86')
    box(tile,(0,59.8,1.97),(13.1,.621,.222),'505366')
    for x in [-4,-2,0,2,4]:
        box(rock,(x,59.751,1.01),(.284,.512,2.04),'b7b0a5')
    finish('Station road • skyline')


def utilities():
    poles=[(-2.24,-7.46),(-2.216,9.79),(-2.289,24.81),(-2.22,38.73),(-2.29,54.47),(-2.38,70.83)]
    steel='5d5b58'
    cable='302f37'
    for i,(x,y) in enumerate(poles):
        p=V((x,y,0))
        tube(rock,[p-Z*.11,p+Z*2.1,p+Z*8.96],[.178,.161,.102],'aaa79e',13,True)
        for z,r,h,c in [(.1,.187,.19,'8b827b'),(.41,.183,.082,'4e5053'),(1.47,.172,.054,'47484d'),(1.68,.178,.071,steel),(4.67,.153,.093,steel),(5.67,.142,.111,steel),(7.78,.133,.091,steel),(8.53,.123,.122,steel)]:
            rod(metal,p+Z*z,p+Z*(z+h),r,c,11)
        for j in range(7):
            z=.52+j*.121
            rod(paint,p+Z*z,p+Z*(z+.121),.178,'edb546' if j%2==0 else '323032',12)
        for j in range(12):
            s=1 if j%2 else -1
            q=p+Z*(2.31+j*.319)
            rod(metal,q,q+X*.326*s,.016,steel)
        for z,length in [(8.43,2.16),(7.64,1.27),(5.41,.886)]:
            q=p+Z*z-Y*.154
            box(metal,q,(length,.077,.103),steel)
            for side in (-1,1):
                rod(metal,q-Z*.504,q+X*side*length*.421,.021,steel)
                base=q+X*side*length*.45
                rod(metal,base,base+Z*.246,.025,steel)
                for j in range(3):
                    rod(paint,base+Z*(.087+j*.046),base+Z*(.122+j*.046),.069,'dddbca')
        if i%2:
            q=p+X*.418+Z*6.304
            rod(metal,q-Z*.436,q+Z*.431,.292,'9f9f9d',14)
            for z in [-.432,.27,.45]:rod(metal,q+Z*z,q+Z*(z+.034),.313,'696b6d',14)
            for d in [-1,1]:
                tube(paint,[q+Z*.458+X*.128*d,q+Z*.863+X*.179*d,q+Z*1.083+X*.47*d,p+X*.52*d+Z*7.85],.021,cable)
                box(metal,p+Z*(6.056+d*.086)+X*.25,(.694,.193,.082),steel)
        # Narrow municipal LED lantern; its underside faces the carriageway.
        q=p+Z*4.118
        rod(metal,q,q+X*.694+Z*.171,.037,'7f8082')
        rod(metal,q-Z*.32,q+X*.572+Z*.116,.019,'7b7a79')
        box(metal,q+X*.815+Z*.184,(.594,.227,.104),'64676a',tilt=.149)
        box(paint,q+X*.825+Z*.13,(.503,.192,.055),'ffefd4',tilt=.149)
        if i+1<len(poles):
            x2,y2=poles[i+1]
            for j,(dx,z,sag,r) in enumerate([(-.978,8.669,.54,.013),(.976,8.669,.53,.012),(-.573,7.881,.667,.012),(.573,7.881,.67,.014),(.413,5.657,.619,.027),(-.407,5.657,.63,.02),(.41,5.573,.603,.008),(.186,4.69,.381,.015)]):
                path=[]
                for k in range(14):
                    t=k/13
                    path.append((x*(1-t)+x2*t+dx,y*(1-t)+y2*t-.152,z-sag*4*t*(1-t)))
                tube(paint,path,r,cable,5)
            for side in (-1,1):
                for k in range(2):
                    end=p+X*(side*7.02)+Y*(3.5*side)+Z*(4.714+k*.07)
                    tube(paint,bezier([p+Z*(5.471+k*.083),p+X*(side*2.6)+Y*(1.16*side)+Z*(4.481+k*.068),end],5),.012,cable,5)
    # School-route plaque and round orange road mirror on opposite sides of the junction.
    s=V((-2.179,11.874,0))
    rod(metal,s,s+Z*2.84,.048,'d6d6d3')
    box(metal,s+Z*2.478,(.63,.077,.631),'999891')
    sign(s+Z*2.478-Y*.042,X*.599,Z*.599,1)
    q=V((1.98,11.88,0))
    orange='e96b32'
    rod(paint,q,q+Z*2.561,.056,orange,9)
    rod(paint,q+Z*2.437,q+Z*2.437-X*.235,.052,orange)
    for h in [.65,.846,1.041]:
        rod(paint,q+Z*h,q+Z*(h+.071),.058,'f1e4cf')
    p=q+Z*2.531-X*.25
    n=V((-.42,-1,-.22)).normalized()
    u,v=basis(n)
    rod(paint,p-n*.112,p+n*.012,.431,orange,36)
    rod(paint,p,p+n*.021,.393,'5a4944',36)
    m=mesh(mirror)
    start=m.vert(p+n*.101,white,(.5,.5))
    for ring in range(1,6):
        t=ring/5
        for k in range(36):
            a=tau*k/36
            m.vert(p+n*(.101-.073*t*t)+(u*cos(a)+v*sin(a))*.371*t,white,(.5+.499*cos(a)*t,.5+.499*sin(a)*t))
        for k in range(36):
            ix=start+1+(ring-1)*36
            j,l=ix+k,ix+(k+1)%36
            m.face((start,j,l) if ring==1 else (j-36,j,l,l-36),True)
    finish('Crossing • safety mirror and service lines')


def deliver():
    print('Assembled %d unique triangles, %d draws.'%(sum(len(p.vertices)-2 for me in bpy.data.meshes for p in me.polygons),len(scene.objects)),flush=True)
    if 'study' not in sys.argv:
        bpy.ops.export_scene.gltf(filepath=str(asset),export_format='GLB',export_vertex_color='ACTIVE',export_all_vertex_colors=False,export_yup=True,export_cameras=False,export_lights=False,export_extras=False)
        print('Avenue:',round(asset.stat().st_size/1e6,2),'MB',flush=True)
    for m in materials:
        nt=m.node_tree; base=nt.nodes.get('Principled BSDF').inputs['Base Color']
        col=nt.nodes.new('ShaderNodeVertexColor'); col.layer_name='Color'; col.location=(-841,790)
        if base.is_linked:
            mul=nt.nodes.new('ShaderNodeMixRGB'); mul.blend_type='MULTIPLY'; mul.location=(-435,583); mul.inputs[0].default_value=1
            nt.links.new(base.links[0].from_socket,mul.inputs[1]); nt.links.new(col.outputs[0],mul.inputs[2]); nt.links.new(mul.outputs[0],base)
        else:
            nt.links.new(col.outputs[0],base)
    for ob in scene.objects:
        if ob.name.startswith('LOD1_'): ob.hide_render=True; ob.hide_viewport=True
    cam=bpy.data.cameras.new('Spring walk'); camera=bpy.data.objects.new('Spring walk',cam); scene.collection.objects.link(camera)
    def frame(p,target,angle=63):
        camera.location=p; camera.rotation_euler=(V(target)-V(p)).to_track_quat('-Z','Y').to_euler();cam.angle=radians(angle)
    frame((0,-5,1.45),(0,5,1.65))
    scene.camera=camera
    key=bpy.data.lights.new('4 pm','SUN');key.energy=5.16;key.color=(1,.84,.69);key.angle=radians(2.3)
    sun=bpy.data.objects.new('4 pm',key);scene.collection.objects.link(sun)
    sun.rotation_euler=V((.53,.54,-.85)).to_track_quat('-Z','Y').to_euler()
    scene.world=bpy.data.worlds.new('Aozora')
    sky=scene.world.node_tree.nodes.get('Background')
    sky.inputs[0].default_value=(.64,.85,1.22,1)
    sky.inputs[1].default_value=1.23
    scene.render.engine='CYCLES'; scene.cycles.samples=4; scene.cycles.use_denoising=True
    scene.cycles.max_bounces=2;scene.cycles.transparent_max_bounces=19
    scene.view_settings.view_transform='AgX';scene.view_settings.look='AgX - Medium High Contrast'
    scene.render.resolution_x=1120;scene.render.resolution_y=630
    scene.render.resolution_percentage=100
    if 'study' not in sys.argv:
        for im in images.values(): im.pack()
        bpy.context.preferences.filepaths.save_version=0
        bpy.ops.wm.save_as_mainfile(filepath=str(work/'avenue.blend'))
    if 'proof' in sys.argv or 'study' in sys.argv:
        if 'pan' in sys.argv: frame((.31,-5.17,1.48),(-.156,5,2.27),67)
        scene.render.filepath=str(work/'hero.png')
        bpy.ops.render.render(write_still=True)
    if 'angles' in sys.argv:
        frame((-1.35,-1.55,1.34),(2.31,2.4,1.92),71)
        scene.render.filepath=str(work/'low.png')
        bpy.ops.render.render(write_still=True)
        frame((1.03,4.46,1.55),(-.82,15,2.03),68)
        scene.render.filepath=str(work/'corner.png')
        bpy.ops.render.render(write_still=True)


cherry()
green_tree()
street()
hedge()
gate()
boundaries()
neighborhood()
utilities()
deliver()
