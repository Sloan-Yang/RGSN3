"""Local look development only, run after export via -- --preview."""
import bpy
from pathlib import Path
from math import radians
from mathutils import Vector

scene=bpy.context.scene
scene.render.engine='CYCLES'
scene.cycles.samples=4
scene.cycles.use_denoising=True
scene.cycles.max_bounces=3
scene.cycles.diffuse_bounces=2
scene.render.resolution_percentage=100
scene.render.resolution_x=1088
scene.render.resolution_y=612
scene.world.use_nodes=True
background=scene.world.node_tree.nodes.get('Background')
background.inputs['Color'].default_value=(.543,.768,1.,1.)
background.inputs['Strength'].default_value=1.24
scene.view_settings.exposure=.35
bpy.ops.object.camera_add()
scene.camera=cam=bpy.context.object

def light(kind,p,d,color,power,w):
    bpy.ops.object.light_add(type=kind,location=p)
    l=bpy.context.object
    l.rotation_euler=Vector(d).to_track_quat('-Z','Y').to_euler()
    l.data.energy=power
    l.data.color=color
    if kind=='SUN':l.data.angle=w
    else:l.data.shape='DISK';l.data.size=w

light('SUN',(-5,-1,3),(1,.34,-.37),(1,.84,.62),6,.092)
light('AREA',(-3.93,-.17,1.63),(1,0,-.23),(.84,.92,1),278,3.32)
light('AREA',(.87,1.74,2.87),(0,0,-1),(1,.86,.72),135,4.23)
light('AREA',(-.21,5.15,2.53),(0,0,-1),(1,.82,.65),65,1.)

def preview(name,p,target,fov):
    cam.location=p
    cam.rotation_euler=(Vector(target)-cam.location).to_track_quat('-Z','Y').to_euler()
    cam.data.angle=radians(fov)
    scene.render.filepath=str(Path(bpy.data.filepath).parent/(name+'.png'))
    bpy.ops.render.render(write_still=True)

preview('room',(1.49,-4.38,1.53),(-.802,1,1.214),68)
preview('lounge',(-.84,-4.313,1.4),(-1.621,.931,1.145),75)
