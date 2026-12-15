"""Bake one diffuse bounce and a box-projected reflection probe from the delivered room."""
from math import cos, sin, sqrt, pi
from pathlib import Path

import bpy
from mathutils import Vector
from mathutils.bvhtree import BVHTree
import numpy as np

ASSETS = Path(__file__).resolve().parents[1] / 'assets'
# Meters, in Bevy axes. Keep the grid bounds slightly outside the room so
# the first and last cell centers are just inside the floor/walls.
NX, NY, NZ = 17, 7, 21
EXTENT = (8.10, 3.15, 10.10)
CUBE = 128
SUN = Vector((-1, -.34, .37)).normalized()
SKY = np.array([1.79, 2.12, 2.58], dtype='f')
DAY = np.array([5.4, 4.04, 2.91], dtype='f')


def surface_rgb(mat):
    # Linear mean pigment for the diffuse bounce. Thin details are handled
    # by the realtime renderer, not averaged into the normal field here.
    bs = next(n for n in mat.node_tree.nodes if n.type == 'BSDF_PRINCIPLED')
    base = bs.inputs['Base Color']
    color = np.array(base.default_value[:3])
    if base.is_linked:
        tex = next((n for n in mat.node_tree.nodes if n.type == 'TEX_IMAGE' and n.image.colorspace_settings.name == 'sRGB'), None)
        if tex:
            values = np.empty(len(tex.image.pixels), dtype='f')
            tex.image.pixels.foreach_get(values)
            color = values.reshape(-1, 4)[::23, :3].mean(0)
    return color.clip(.03, .94)


def load_geometry():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=str(ASSETS / 'room.glb'))
    vertices, triangles, pigment = [], [], []
    colors = {}
    for obj in bpy.context.scene.objects:
        if obj.type != 'MESH':
            continue
        mesh = obj.data
        pos = np.empty((len(mesh.vertices), 3), 'f')
        mesh.vertices.foreach_get('co', pos.ravel())
        matrix = np.asarray(obj.matrix_world)
        pos = pos @ matrix[:3, :3].T + matrix[:3, 3]
        # Ignore external scenery: the glazing is a daylight emitter in the
        # bake. Geometry outside still occludes the realtime direct shadows.
        if pos[:, 0].max() < -4.04:
            continue
        tr = np.empty((len(mesh.loop_triangles), 3), 'i')
        mesh.loop_triangles.foreach_get('vertices', tr.ravel())
        ids = np.empty(len(tr), 'i')
        mesh.loop_triangles.foreach_get('material_index', ids)
        # Recover the actual oak, plaster and upholstery pigments; Blender's
        # glTF importer leaves the Principled socket white under COLOR_0.
        channel = mesh.color_attributes.active_color
        values = np.empty((len(channel.data), 4), 'f')
        channel.data.foreach_get('color', values.ravel())
        if channel.domain == 'CORNER':
            indices = np.empty_like(tr)
            mesh.loop_triangles.foreach_get('loops', indices.ravel())
        else:
            indices = tr
        paint = values[indices, :3].mean(axis=1)
        for i, mat in enumerate(mesh.materials):
            if mat not in colors:
                colors[mat] = surface_rgb(mat)
            mask = ids == i
            triangles.extend((tr[mask] + len(vertices)).tolist())
            pigment.append(colors[mat] * paint[mask])
        vertices.extend(pos.tolist())
    return BVHTree.FromPolygons(vertices, triangles, all_triangles=True), np.concatenate(pigment)


def radiance(origin, direction):
    hit, normal, idx, _ = bvh.ray_cast(origin, direction, 18)
    if hit is None or hit.x < -4.08:
        return SKY * (.96 + .26 * direction.z)
    if normal.dot(direction) > 0:
        normal.negate()
    cosine = normal.dot(SUN)
    # Warm multibounce floor + cool sky from the left window. The directional
    # component is shadow tested at the first hit, never at the probe itself.
    diffuse = .39 + .26 * max(-normal.x, 0) + .11 * normal.z
    direct = 0
    if cosine > 0 and bvh.ray_cast(hit + normal * .004, SUN, 14)[0] is None:
        direct = cosine
    return albedo[idx] * (diffuse + DAY * direct)


def volume(samples):
    # Project Fibonacci sphere samples onto the six cosine lobes. Bevy packs
    # directions along depth, then the two signs along the atlas height.
    rays = []
    for i in range(samples):
        z = (i + .5) * 2 / samples - 1
        a = pi * (3 - sqrt(5)) * i
        rays.append(Vector((cos(a) * sqrt(1-z*z), sin(a) * sqrt(1-z*z), z)))
    axes = np.array([(d.x, d.z, -d.y) for d in rays], 'f').T
    weights = np.stack([axes, -axes], axis=1).clip(min=0)
    weights /= weights.sum(axis=2, keepdims=True)
    atlas = np.ones((3, NZ, 2, NY, NX, 4), '<f2')
    for z in range(NZ):
        for y in range(NY):
            for x in range(NX):
                origin = Vector((((x + .5) / NX - .5) * EXTENT[0],
                                 (.5 - (z + .5) / NZ) * EXTENT[2],
                                 ((y + .5) / NY - .5) * EXTENT[1] + 1.525))
                values = np.asarray([radiance(origin, d) for d in rays])
                atlas[:, z, :, y, x, :3] = weights @ values
    atlas.tofile(ASSETS / 'room-diffuse.rgba16f')
    print('ambient cube luminance range', np.percentile(atlas[..., :3], [2, 50, 98]))


def cubemap():
    # WebGPU order +X, -X, +Y, -Y, +Z, -Z; convert directions to Blender.
    data = np.ones((6, CUBE, CUBE, 4), '<f2')
    origin = Vector((0, 0, 1.525))
    for row in range(CUBE):
        v = (row + .5) * 2 / CUBE - 1
        for col in range(CUBE):
            u = (col + .5) * 2 / CUBE - 1
            faces = [(1,-v,-u), (-1,-v,u), (u,1,v), (u,-1,-v), (u,-v,1), (-u,-v,-1)]
            for face, (x, y, z) in enumerate(faces):
                data[face, row, col, :3] = radiance(origin, Vector((x, -z, y)).normalized())
    data.tofile(ASSETS / 'room-specular.rgba16f')


bvh, albedo = load_geometry()
volume(216)
cubemap()
