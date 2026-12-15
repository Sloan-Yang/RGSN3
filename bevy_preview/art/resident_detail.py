"""Close-up geometry for the LYQ21 version of sample_004."""
from math import pi, sin, cos, tau
from random import Random

import bpy
import numpy as np
from mathutils import Vector, kdtree


def stitches(u, v):
    # Blender UVs run upward; the LYQ21 atlas was authored from the top down.
    y = 1 - v
    def ridge(z, w):
        return np.exp(-np.square(z / w))
    def stitch(t):
        return np.clip(0.65 + 0.9*np.cos(tau*t), 0, 1)
    pockets = ridge(abs(u-.27)-.0106, .0016) * (y < .24) * (y > .036)
    hem = ridge(y-.040+.032*ridge(u-.26,.163), .0015) * (u < .545)
    return pockets * stitch(y*132) + hem*stitch(u*133)


def surface_triangle(mesh, uv):
    layer = mesh.uv_layers.active.data
    for tri in mesh.loop_triangles:
        a, b, c = [layer[i].uv for i in tri.loops]
        ab, ac, ap = b-a, c-a, uv-a
        area = ab.cross(ac)
        if abs(area) < 1e-10:
            continue
        t, s = ap.cross(ac)/area, ab.cross(ap)/area
        if min(t, s, 1-t-s) >= 0:
            return list(zip(tri.vertices, (1-t-s,t,s)))
    raise ValueError(f'Fastener outside fabric at {uv}')


def bind(name, parent, vertices, faces, influences, pigment, metallic, roughness):
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(vertices, [], faces)
    mesh.polygons.foreach_set('use_smooth', np.ones(len(faces), dtype=bool))
    obj = bpy.data.objects.new(name, mesh)
    parent.users_collection[0].objects.link(obj)
    obj.parent = parent.parent
    obj.modifiers.new('Skin', 'ARMATURE').object = parent.find_armature()
    # Descend from the same joint palette as the source mesh. No new bones.
    groups = {}
    for vid, terms in enumerate(influences):
        weights = {}
        for source, coeff in terms:
            for joint in parent.data.vertices[source].groups:
                weights[joint.group] = weights.get(joint.group,0.) + joint.weight*coeff
        for j, w in sorted(weights.items(), key=lambda pair:-pair[1])[:4]:
            if w < 1e-5:
                continue
            if j not in groups:
                groups[j] = obj.vertex_groups.new(name=parent.vertex_groups[j].name)
            groups[j].add([vid],w,'REPLACE')
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    bs = mat.node_tree.nodes['Principled BSDF']
    bs.inputs['Base Color'].default_value = (*pigment,1)
    bs.inputs['Roughness'].default_value = roughness
    bs.inputs['Metallic'].default_value = metallic
    mesh.materials.append(mat)


def button(shirt):
    # A turned brass snap with a rolled rim. Interpolate the joint weights and
    # the cloth frame at the original button on the front placket.
    me = shirt.data
    terms = surface_triangle(me, Vector((.270, .975)))
    p = sum((w*me.vertices[i].co for i,w in terms), Vector())
    n = sum((w*me.vertices[i].normal for i,w in terms), Vector()).normalized()
    if n.z < 0:
        n.negate()
    u = Vector((1,0,0)).cross(n).normalized()
    v = n.cross(u)
    verts, faces = [], []
    for row,(r,h) in enumerate([(10,-1),(10.6,.4),(10.2,2.3),(9.4,3.2),(8.9,3.2),
                                 (8.5,2.4),(7.6,2.3),(7.1,2.9),(5.1,3.5),(0.01,4.1)]):
        for k in range(40):
            a = tau*k/40
            verts.append(p + n*(h+.8)*.001 + (u*cos(a)+v*sin(a))*r*.001)
            if row:
                i,j = 40*row+k,40*row+(k+1)%40
                faces.append((i-40,j-40,j,i))
    bind('Brass snap', shirt, verts, faces, [terms]*len(verts), (.62,.285,.069), .76, .36)


def flyaways(source, bangs):
    # Small asymmetric locks follow the original front and temple shells.
    # Guide positions are in the card's bind pose, millimetres (x,forward,up).
    if bangs:
        guides = [
            [(0,71,1680),(23,118,1699),(46,132,1668),(51,132,1620),(43,115,1583)],
            [(4,92,1681),(10,121,1650),(18,125,1628),(26,120,1605),(23,109,1584)],
            [(15,94,1690),(47,89,1701),(92,74,1672),(111,72,1622),(109,72,1573),(74,79,1523)],
            [(24,101,1690),(52,124,1662),(73,119,1629),(77,111,1588),(62,103,1540)],
            [(14,84,1690),(33,80,1710),(76,64,1690),(110,59,1640),(109,63,1594)],
        ]
    else:
        guides = [
            [(74,57,1586),(86,64,1546),(77,83,1492),(64,95,1431),(61,100,1402),(60,103,1361)],
            [(74,76,1556),(55,92,1506),(49,101,1462),(51,104,1421),(45,97,1387),(34,107,1351)],
        ]
    tree = kdtree.KDTree(len(source.data.vertices))
    for v in source.data.vertices:
        tree.insert(v.co, v.index)
    tree.balance()
    rnd = Random(404 if bangs else 441).uniform
    verts, faces, weights = [], [], []
    for curve in guides:
        for side in (-1,1):
            for _ in range(7):
                dx, dy, dz = rnd(-5,6), rnd(-3,7), rnd(-8,7)
                end = rnd(-11,2)
                width = rnd(.00022,.00053)
                points = []
                for k,(x,y,z) in enumerate(curve):
                    f = k/(len(curve)-1)
                    points.append(Vector((side*(x+dx+rnd(-1,1)), -(y+dy), z+dz+f*f*end)) * .001)
                path = [points[0], *points, points[-1]]
                count = 6*(len(points)-1)
                for step in range(count+1):
                    seg = min(len(points)-2,step//6)
                    a,b,c,d = path[seg:seg+4]
                    t = step/6-seg
                    p = b + .5*t*((c-a) + t*((2*a-5*b+4*c-d) + t*(3*b-3*c+d-a)))
                    near = tree.find_n(p,4)
                    w = [(i,1/(r+.0008)) for _,i,r in near]
                    total = sum(weight for _,weight in w)
                    terms = [(i, weight/total) for i,weight in w]
                    # A tapered ribbon, viewed from either side in silhouette.
                    tangent = (c-a).normalized().lerp((d-b).normalized(),t)
                    delta = tangent.cross(Vector((.3*side,-1,.11))).normalized()
                    delta *= width*(.04 + sin(pi*step/count)**.72)
                    k = len(verts)
                    verts.extend((p-delta,p+delta))
                    weights.extend((terms,terms))
                    if step:
                        faces.append((k-2,k-1,k+1,k))
    bind('Flyaway fringe' if bangs else 'Flyaway temple', source, verts, faces, weights,
         (.215,.014,.034), 0, .52)
