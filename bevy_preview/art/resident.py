"""Assemble the installed sample_004 card with its XA motions for Bevy."""
from collections import defaultdict
from pathlib import Path
import json
import math
import os
import sys

import bpy
import numpy as np
from mathutils import Quaternion, Vector

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'blender_addon'))
sys.path.insert(0, str(Path(__file__).parent))
from js3_studio import catalog, codec, rig, scene
from resident_detail import button, flyaways, stitches

DATA = catalog.data_folder(os.environ.get('RGSN3_ROOT', r'D:\Game\AI3_xp_2\rgsn3'))
CARD = ROOT / 'refined/characters/sample_004.pp'
OUTFIT = DATA / 'SAVE/M_COS/LYQ21/LYQ21.pp'
ASSETS = ROOT / 'bevy_preview/assets'
WORK = ROOT / 'target/bevy_art/resident'
CTX = bpy.context
rng = np.random.default_rng(404)


def surface_type(obj, name):
    source = obj['js3_source'].lower()
    if source.startswith('hair'):
        return 'Hair'
    if source == 'body.xx' or name in ('m01_kao', 'm01_mimi'):
        return 'Skin'
    if any(key in name for key in ('mehi', 'hitomi', 'mesiro')):
        return 'Eye'
    if 'kutibiru' in name:
        return 'Lip'
    if 'matuge' in name or 'mayu' in name:
        return 'Lash'
    return {201: 'Indigo', 203: 'Pleats', 303: 'Leather', 504: 'Silver'}.get(catalog.slot(source), 'Trim')


def data_map(name, rgb):
    # Serialize the non-colour channels without a view transform. Keep them in
    # the blend as well, so reopening an asset never needs the game directory.
    h, w = rgb.shape[:2]
    image = bpy.data.images.new(name, width=w, height=h, alpha=False, is_data=True)
    pixels = np.ones((h, w, 4), np.float32)
    pixels[:, :, :3] = np.clip(rgb, 0, 1)
    image.pixels.foreach_set(pixels.ravel())
    image.filepath_raw = str(WORK / (name + '.png'))
    image.file_format = 'PNG'
    image.save()
    image.pack()
    return image


def microsurface(kind, source):
    # Derive seams and the metal button from the actual tailoring UVs. The
    # grain is in tangent space, not painted highlights on the colour map.
    w, h = source.size[:]
    size = 1024
    u, v = np.meshgrid((np.arange(size, dtype='f') + .5) / size,
                       (np.arange(size, dtype='f') + .5) / size)
    grain = rng.normal(0, 1, u.shape).astype('f')
    metal = np.zeros_like(u)
    if kind == 'Skin':
        pore = (grain + np.roll(grain, 1, 0) + np.roll(grain, 1, 1)) / 3
        height = .034 * grain + .038 * pore
        roughness = .62 + .04 * pore
    elif kind == 'Hair':
        strand = np.sin(2 * np.pi * (202 * u + .43 * np.sin(22 * v + 14 * u)))
        height = .055 * strand + .026 * np.sin(2 * np.pi * (326 * u - 2.6 * v)) + .008 * grain
        roughness = .51 + .07 * strand
    elif kind == 'Leather':
        height = .042 * grain + .04 * np.sin(96 * v + np.sin(u * 6) * 4)
        roughness = .46 + .045 * grain
    else:
        c = np.empty((h, w, 4), np.float32)
        source.pixels.foreach_get(c.ravel())
        c = c[(h * v).astype(int), (w * u).astype(int), :3]
        red, green, blue = c.transpose(2, 0, 1)
        metal = np.clip((red - blue) * 13, 0, 1) * np.clip(green * 16, 0, 1)
        weave = np.sin(2 * np.pi * (241 * u + 157 * v)) * np.cos(2 * np.pi * (31 * u - 123 * v))
        height = .105 * weave + .018 * grain + 2.7 * green + .6 * metal
        roughness = .75 + .046 * weave - .46 * metal
        if kind == 'Indigo':
            thread = stitches(u, v)
            height += .47 * thread
            roughness -= .13 * thread
    dy, dx = np.gradient(height)
    n = np.stack((-dx, -dy, np.ones_like(dx)), axis=2)
    n /= np.linalg.norm(n, axis=2, keepdims=True)
    normal = data_map(kind + '-normal', n * .5 + .5)
    packed = data_map(kind + '-finish', np.stack((np.ones_like(u), roughness, metal), axis=2))
    return normal, packed


def paint(obj, family_maps):
    mat = obj.active_material
    label = mat.name.lower().partition('.')[0]
    kind = surface_type(obj, label)
    mat.name = f'{kind}_{label}'
    nodes, links = mat.node_tree.nodes, mat.node_tree.links
    tex = next(node.image for node in nodes if node.type == 'TEX_IMAGE' and node.label.startswith('原色'))
    nodes.clear()

    def node(t, x, y):
        n = nodes.new('ShaderNode' + t)
        n.location = (x, y)
        return n

    def image(im, x, y):
        n = node('TexImage', x, y)
        n.image = im
        return n

    albedo = image(tex, -810, 370)
    bs = node('BsdfPrincipled', 0, 250)
    out = node('OutputMaterial', 340, 260)
    links.new(bs.outputs[0], out.inputs['Surface'])
    col = albedo.outputs['Color']
    if kind == 'Lash':
        # The source pigment of the brows/lashes is a material multiplier.
        tint = node('MixRGB', -410, 360)
        tint.blend_type = 'MULTIPLY'
        tint.inputs[0].default_value = 1
        tint.inputs[2].default_value = mat.diffuse_color
        links.new(col, tint.inputs[1])
        col = tint.outputs[0]
    links.new(col, bs.inputs['Base Color'])
    if kind in ('Lip', 'Lash', 'Silver') or 'mehi' in label:
        mat.surface_render_method = 'BLENDED'
        links.new(albedo.outputs['Alpha'], bs.inputs['Alpha'])
    # All layers have a front and a back in the source. Cull inside faces
    # rather than lighting their coincident, opposing normals on the outside.
    mat.use_backface_culling = kind not in ('Silver', 'Lash', 'Lip', 'Eye')
    bs.inputs['Specular IOR Level'].default_value = {'Skin': .24, 'Eye': .29, 'Lash': .06}.get(kind, .38)
    bs.inputs['Roughness'].default_value = {'Lip': .37, 'Eye': .31, 'Silver': .22}.get(kind, .62)
    if 'hitomi' in label:
        bs.inputs['Coat Weight'].default_value = .25
        bs.inputs['Coat Roughness'].default_value = .15
    if kind == 'Silver':
        bs.inputs['Metallic'].default_value = .79
    if kind in ('Skin', 'Hair', 'Indigo', 'Pleats', 'Leather'):
        if kind not in family_maps:
            family_maps[kind] = microsurface(kind, tex)
        normal, finish = family_maps[kind]
        bump = node('NormalMap', -350, -395)
        links.new(image(normal, -800, -420).outputs[0], bump.inputs['Color'])
        links.new(bump.outputs[0], bs.inputs['Normal'])
        split = node('SeparateColor', -350, -70)
        links.new(image(finish, -800, -40).outputs[0], split.inputs[0])
        links.new(split.outputs['Green'], bs.inputs['Roughness'])
        links.new(split.outputs['Blue'], bs.inputs['Metallic'])
    nodes.active = albedo


def fit_dress(obj):
    # This is a fixed, dressed presentation mesh, not a wardrobe editor.
    # Remove skin fully covered by the denim and boots to prevent pokethrough.
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    remove = []
    for v in bm.verts:
        x, y, z = v.co
        # The thigh parts end at .737. Retain the overlapping hip section
        # above them: the moving hem reaches .85 even in the bind pose.
        if z < .415 or (.931 < z < 1.247 and abs(x) < .205):
            remove.append(v)
        elif 1.247 <= z < 1.37 and abs(x) < .133:
            v.co.y = y * (1 - .066 * min(1, (1.37 - z) / .046))
    if remove:
        bmesh.ops.delete(bm, geom=remove, context='VERTS')
    bm.to_mesh(obj.data)
    bm.free()
    obj.data.update()


def facial_shapes(obj):
    if not obj.data.shape_keys:
        return
    titles = {'眨眼': 'Blink', '微笑': 'Smile', '张嘴': 'Speak'}
    for key in list(obj.data.shape_keys.key_blocks)[1:]:
        region = key.name.partition(' · ')[0]
        if region in titles:
            key.name = titles[region]
        else:
            obj.shape_key_remove(key)


def assemble():
    card = catalog.Item('sample_004', 'NPC', str(CARD))
    collection = scene.import_model(CTX, card, False, str(OUTFIT), DATA, separate=False)
    arm = scene.armature(collection)
    arm.name = 'sample_004'
    groups = defaultdict(list)
    pbr = {}
    used = set()
    for ob in list(collection.all_objects):
        if ob == arm:
            continue
        src = ob['js3_source'].lower()
        if (not ob.visible_get() or ob.active_material.name == 'a40_12_01_01'
                or (src == 'body.xx' and 'karada' not in ob.active_material.name)):
            bpy.data.objects.remove(ob, do_unlink=True)
            continue
        if src == 'body.xx':
            fit_dress(ob)
            if not ob.data.polygons:
                bpy.data.objects.remove(ob, do_unlink=True)
                continue
        facial_shapes(ob)
        # XX's implicit fourth influence is 1-sum(w0..2). Roundoff can
        # otherwise consume dozens of slots with zero-weight helper nodes.
        for vert in ob.data.vertices:
            used.update(ob.vertex_groups[g.group].name for g in vert.groups if g.weight > 1e-5)
        groups[ob.active_material].append(ob)
    bpy.ops.object.select_all(action='DESELECT')
    for mat, batch in groups.items():
        paint(batch[0], pbr)
        if len(batch) == 1 or any(o.data.shape_keys for o in batch):
            continue
        CTX.view_layer.objects.active = batch[0]
        for ob in batch:
            ob.select_set(True)
        bpy.ops.object.join()
        batch[0].name = mat.name
        batch[0].select_set(False)
        if mat.name.startswith('Indigo_'):
            button(batch[0])
        elif mat.name in ('Hair_m01_kamif', 'Hair_m01_kamis'):
            flyaways(batch[0], mat.name.endswith('f'))
    # Original PP packs contain locator hierarchies for optional items. Keep
    # the complete parent chain of every weighted joint, nothing else.
    keep = used.copy()
    for name in used:
        keep.update(b.name for b in arm.data.bones[name].parent_recursive)
    CTX.view_layer.objects.active = arm
    arm.select_set(True)
    bpy.ops.object.mode_set(mode='EDIT')
    for b in list(arm.data.edit_bones):
        if b.name not in keep:
            arm.data.edit_bones.remove(b)
    bpy.ops.object.mode_set(mode='OBJECT')
    print('sample_004:', len(used), 'deform joints,', len(arm.data.bones), 'with parents')
    return collection, arm


def idle_gesture(arm, action):
    # Animate on top of the standing XA, rather than repeatedly playing its
    # half-second hold. Look toward the lens, shift weight, let the ponytail lag.
    old = action.layers[0].strips[0].channelbags[0].fcurves
    for curve in list(old):
        if curve.keyframe_points:
            curve.keyframe_points[0].co[1] = curve.evaluate(5)
            while len(curve.keyframe_points) > 1:
                curve.keyframe_points.remove(curve.keyframe_points[-1], fast=True)
            curve.update()
    CTX.scene.frame_set(1)
    # The original hold is perfectly symmetrical. Plant the right foot,
    # slightly open the other hip and relax the elbows in the still pose.
    for name, axis, angle in (
        ('UplegL', (0, 1, 0), -.078), ('UplegR', (0, 1, 0), .027),
        ('UplegL', (1, 0, 0), -.077), ('FootL', (0, 0, 1), .14),
        ('FootR', (0, 0, 1), -.10), ('FootL', (1, 0, 0), .074),
        ('ArmR', (0, 1, 0), .08), ('UdeR', (1, 0, 0), -.245),
        ('ArmL', (1, 0, 0), .105), ('ArmL', (0, 1, 0), -.064),
        ('UdeL', (1, 0, 0), -.153), ('Neck', (0, 1, 0), -.038),
    ):
        bone = arm.pose.bones[f'a01_J_{name}_01']
        local = bone.matrix.to_quaternion().inverted() @ Vector(axis)
        bone.rotation_quaternion = bone.rotation_quaternion @ Quaternion(local, angle)
        bone.keyframe_insert('rotation_quaternion', frame=1, group=bone.name)
    CTX.view_layer.update()
    for name, amp, axis, lag in (
        ('a01_J_Neck_02', .114, (0, 0, 1), 0),
        ('a01_J_Neck_01', .044, (1, 0, 0), .6),
        ('a01_J_Spin_02', .023, (1, 0, 0), 1.1),
        ('a01_J_Spin_01', .026, (0, 0, 1), .18),
        ('s01_J_kamiB_02', .075, (0, 1, 0), -.8),
        ('s01_J_kamiB_04', .049, (1, 0, 0), -1.5),
    ):
        bone = arm.pose.bones.get(name)
        if bone is None and name.startswith('s01_'):
            continue
        q = bone.rotation_quaternion.copy()
        local = bone.matrix.to_quaternion().inverted() @ Vector(axis)
        for frame in range(1, 182, 6):
            phase = math.tau * (frame - 1) / 180
            value = math.sin(phase + lag) * .77 + .23 * math.sin(phase * 2 + lag)
            bone.rotation_quaternion = q @ Quaternion(local, amp * value)
            bone.keyframe_insert('rotation_quaternion', frame=frame, group=bone.name)
    action.frame_end = 181
    CTX.scene.frame_end = 181
    CTX.scene.frame_set(1)


def ground(arm, boots):
    # The old XA vertical offsets fit the original flat shoes, not this pair
    # of tall boots. Solve the shared root from the deformed soles per frame.
    action = arm.animation_data.action
    root = arm.pose.bones['All_Root']
    up = root.bone.matrix_local.to_3x3().inverted() @ Vector((0, 0, 1))
    points = np.empty((len(boots.data.vertices), 3), dtype='f')
    keys = []
    for frame in range(1, int(action.frame_end) + 1 if action.name == 'Walk' else 2):
        CTX.scene.frame_set(frame)
        shoe = boots.evaluated_get(CTX.evaluated_depsgraph_get())
        shoe.data.vertices.foreach_get('co', points.ravel())
        keys.append(root.location.copy() - up * (float(points[:, 2].min()) + .001))
    for frame, value in enumerate(keys, 1):
        root.location = value
        root.keyframe_insert('location', frame=frame, group=root.name)
    CTX.scene.frame_set(1)


def export():
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.context.preferences.filepaths.save_version = 0
    CTX.scene.render.fps = 30
    ASSETS.mkdir(parents=True, exist_ok=True)
    WORK.mkdir(parents=True, exist_ok=True)
    collection, arm = assemble()
    motion = 'ax01_01_01.xa'
    clips = codec.Pack(DATA / catalog.BASE).read(motion)
    cloth = list(catalog.garment_tracks(DATA, json.loads(collection['js3_garments']), motion))
    boots = next(o for o in collection.all_objects if o.name.startswith('Leather_'))
    rig.animate(CTX, arm, clips, 2, 'Walk', cloth)
    ground(arm, boots)
    rig.animate(CTX, arm, clips, 1, 'Idle', cloth)
    idle_gesture(arm, arm.animation_data.action)
    ground(arm, boots)
    bpy.ops.outliner.orphans_purge(do_recursive=True)
    CTX.scene.name = 'sample_004 • 桜通り'
    bpy.ops.wm.save_as_mainfile(filepath=str(WORK / 'sample_004.blend'), compress=True)
    filepath = ASSETS / 'sample_004.glb'
    bpy.ops.export_scene.gltf(filepath=str(filepath), export_format='GLB', export_yup=True,
        export_tangents=True, export_animations=True, export_animation_mode='ACTIONS',
        export_armature_object_remove=False, export_force_sampling=True,
        export_frame_range=False, export_morph=True, export_morph_animation=False,
        export_morph_normal=True, export_optimize_animation_size=True, export_leaf_bone=False)
    with filepath.open('rb') as file:
        file.seek(12)
        length = int.from_bytes(file.read(4), 'little')
        file.read(4)
        doc = json.loads(file.read(length))
    clips = {a['name'] for a in doc['animations']}
    shapes = {n for m in doc['meshes'] for n in m.get('extras', {}).get('targetNames', [])}
    joints = max(len(s['joints']) for s in doc['skins'])
    assert clips == {'Idle', 'Walk'} and shapes == {'Blink', 'Smile', 'Speak'} and joints <= 256, (clips, shapes, joints)
    triangles = sum(doc['accessors'][p['indices']]['count'] // 3 for m in doc['meshes'] for p in m['primitives'])
    print(filepath, triangles, 'triangles;', joints, 'joints;', clips, shapes)


export()
