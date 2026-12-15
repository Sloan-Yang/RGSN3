"""Editable JS3 assets in Blender: one collection per import, one mesh per XX submesh."""
from contextlib import contextmanager
from dataclasses import asdict
import hashlib
import json
from uuid import uuid4

import bpy
from mathutils import Matrix
import numpy as np

from . import catalog, codec, export, rig
from .materials import Materials

SCALE = 0.085
ROT = np.array(((1, 0, 0), (0, 0, -1), (0, 1, 0)), dtype='f')
ACTOR = {'PLAYER', 'HEAD', 'BODY', 'HAIR', 'CLOTH'}
LABELS = {'PLAYER': '男主', 'BODY': '身体', 'HEAD': '面部', 'CLOTH': '服装', 'HAIR': '头发',
          'MAP': '场景', 'PROP': '道具', 'LOCATOR': '定位节点', 'OTHER': '模型'}


def _layer(name, parent, color):
    collection = bpy.data.collections.new(name)
    parent.children.link(collection)
    collection.color_tag = f'COLOR_{color:02d}'
    return collection


def _body_layers(model):
    """Choose mutually exclusive body patches as in the game; keep all alternates."""
    skin = next((i for i, mat in enumerate(model.materials) if mat.name.lower() == 'a01_m_karada_01'), None)
    pieces = {f.name.lower(): i for i, f in enumerate(model.frames) if f.meshes}

    def count(part):
        index = pieces.get('a01_o_' + part)
        if index is None:
            return 0
        return sum(len(m.faces) for m in model.frames[index].meshes if skin is None or m.material == skin)

    torso = 'hadaka_02' if count('hadaka_02') > count('hadaka_01') else 'hadaka_01'
    tn, kn = count('bodytn'), count('bodykn')
    insert = 'bodykn' if kn and (not tn or (kn == 120 and tn != 108)) else 'bodytn'
    selected = {torso, insert, 'hadakal_01', 'hadakar_01', 'tanimat_000', 'hesot_000'}
    visible = set()
    for name, fi in pieces.items():
        if not name.startswith('a01_o_'):
            continue
        part = name[6:]
        if part in selected or (part.endswith('_01') and part.startswith(('ude', 'te', 'momo', 'sune', 'asikubi', 'asisaki'))):
            meshes = model.frames[fi].meshes
            for mi, mesh in enumerate(meshes):
                if mesh.material == skin or not any(m.material == skin for m in meshes) or (part == 'bodytn' and tn == 28):
                    visible.add((fi, mi))
    return visible


def _hidden(model, role, path, fi, mi, body):
    frame = model.frames[fi]
    name = frame.name.lower()
    mesh = frame.meshes[mi]
    if mesh.material < len(model.materials) and model.materials[mesh.material].diffuse[3] < 0.003:
        return True
    if role == 'BODY' and body:
        return (fi, mi) not in body
    if role == 'PLAYER':
        return not name.startswith('s01_o_') or name.startswith(('s01_o_karada_', 's01_o_kou'))
    if role == 'HEAD':
        return any(tag in name for tag in ('siru', 'namida', 'hoho'))
    if role == 'CLOTH':
        return any(tag in path for tag in ('all_st02', 'all_st03', 'all_st04', 'all_st05', 'all_st06', 'datui', '_atari'))
    return False


def _points(mesh, bind):
    pos, normals = mesh.pos, mesh.normal
    if bind is not None:
        rotation = bind[..., :3, :3]
        pos = np.einsum('...ij,...j->...i', rotation, pos) + bind[..., :3, 3]
        # Inverse transpose via cofactors. Some effects have a collapsed rest axis.
        cofactor = np.cross(rotation[..., [1, 2, 0], :], rotation[..., [2, 0, 1], :])
        sign = np.where(np.linalg.det(rotation) < 0, -1., 1.)
        normals = np.einsum('...ij,...j->...i', cofactor, normals) * sign[..., None]
    normals = normals @ ROT.T
    length = np.linalg.norm(normals, axis=1, keepdims=True)
    normals /= np.maximum(length, 1e-12)
    return pos @ ROT.T * SCALE, normals


def _geometry(name, mesh, bind):
    pos, normals = _points(mesh, bind)
    faces = mesh.faces
    a, b, c = faces.T
    keep = (a != b) & (b != c) & (c != a)
    if not keep.all():
        faces = faces[keep]
    if not len(faces):
        return None, False
    # Winding is normally already correct. Some third-party parts are mirrored.
    a, b, c = faces.T
    cross = np.cross(pos[b] - pos[a], pos[c] - pos[a])
    reverse = bool(np.einsum('ij,ij->', cross, normals[a]) < 0)
    if reverse:
        faces = faces[:, [0, 2, 1]]
    indices = np.ascontiguousarray(faces, dtype=np.int32).ravel()
    data = bpy.data.meshes.new(name)
    data.vertices.add(len(pos))
    data.vertices.foreach_set('co', np.ascontiguousarray(pos, dtype='f').ravel())
    data.loops.add(len(indices))
    data.loops.foreach_set('vertex_index', indices)
    data.polygons.add(len(faces))
    data.polygons.foreach_set('loop_start', np.arange(0, len(indices), 3, dtype=np.int32))
    data.polygons.foreach_set('use_smooth', np.ones(len(faces), dtype=bool))
    data.update(calc_edges=True)
    for i, values in enumerate((mesh.uv, *mesh.extra)):
        uv = data.uv_layers.new(name=f'Extra {i}' if i else 'Albedo', do_init=False)
        if uv is None:
            raise ValueError(f'{name} 的 UV 层数超过 Blender 上限')
        corners = values[indices]
        corners[:, 1] = 1 - corners[:, 1]
        uv.uv.foreach_set('vector', np.ascontiguousarray(corners, dtype='f').ravel())
    data.uv_layers.active_index = 0
    data.uv_layers[0].active_render = True
    # Repeated faces are illegal in Blender. XX originals remain available on export.
    data.validate(clean_customdata=False)
    data.normals_split_custom_set_from_vertices(normals.tolist())
    data.update()
    return data, reverse


def _empty(frame, parent, group, asset):
    obj = bpy.data.objects.new(frame.name or 'JS3', None)
    group.objects.link(obj)
    obj.empty_display_size = 0.012
    obj['js3_asset'] = asset
    obj['js3_node'] = frame.name
    obj.parent = parent
    matrix = Matrix((ROT @ frame.local[:3, :3] @ ROT.T).tolist()).to_4x4()
    matrix.translation = (ROT @ frame.local[:3, 3] * SCALE).tolist()
    obj.matrix_basis = matrix
    return obj


def _part(root, source, model, part, arm, mapping, targets, outerwear):
    role = source.role
    name = source.name.lower()
    label = catalog.HAIR.get(name) or catalog.SLOTS.get(catalog.slot(name)) or LABELS[role]
    group = _layer(f'{part + 1:02d}  {label}  ·  {source.name}', root, 1 + part % 8)
    materials = Materials(model, role)
    body = _body_layers(model) if role == 'BODY' else None
    inner = outerwear and role == 'CLOTH' and 100 <= catalog.slot(name) < 200
    hierarchy = _layer('节点层级  ·  ' + source.name, group, 8) if arm is None else None
    paths, nodes, meshes = [], [], []
    hidden = None
    for fi, frame in enumerate(model.frames):
        parent = frame.parent
        paths.append((paths[parent] if parent is not None else '') + '/' + frame.name.lower())
        if hierarchy is not None:
            nodes.append(_empty(frame, nodes[parent] if parent is not None else None, hierarchy, root['js3_id']))
        for mi, mesh in enumerate(frame.meshes):
            if not len(mesh.faces):
                continue
            invisible = inner or _hidden(model, role, paths[-1], fi, mi, body)
            if invisible and hidden is None:
                hidden = _layer('备用层  ·  ' + label, group, 8)
                hidden.hide_render = True
                hidden.hide_viewport = True
            mat = materials.get(mesh)
            name = frame.name if len(frame.meshes) == 1 else f'{frame.name} · {mi + 1:02d}'
            bind = codec.bind_matrices(model, fi, mi) if arm else None
            geo, reverse = _geometry(name, mesh, bind)
            if geo is None:
                continue
            geo.materials.append(mat)
            obj = bpy.data.objects.new(name, geo)
            (hidden if invisible else group).objects.link(obj)
            obj['js3_asset'] = root['js3_id']
            obj['js3_part'] = part
            obj['js3_frame'] = fi
            obj['js3_mesh'] = mi
            obj['js3_reversed'] = reverse
            obj['js3_node'] = frame.name
            obj['js3_source'] = source.name
            if arm:
                rig.bind(obj, arm, mapping, model, fi, mi)
            else:
                obj.parent = nodes[fi]
            if targets:
                rig.bind_morphs(obj, targets, model, fi, mi)
            meshes.append(obj)
    return meshes


def _rig_role(source):
    if source.role == 'CLOTH' and 401 <= catalog.slot(source.name) <= 405:
        return 'HEAD_CLOTH'
    return source.role if source.role in ACTOR else 'OTHER'


@contextmanager
def _transaction(context, new_scene):
    """Rollback only newly created datablocks, never clear the user's file."""
    previous = context.scene
    selected = list(context.selected_objects)
    active = context.view_layer.objects.active
    families = (bpy.data.scenes, bpy.data.collections, bpy.data.objects, bpy.data.meshes,
                bpy.data.armatures, bpy.data.images, bpy.data.materials)
    existing = {item.as_pointer() for family in families for item in family}
    done = False
    try:
        if new_scene:
            scene = bpy.data.scenes.new(new_scene)
            scene.view_settings.view_transform = 'Standard'
            scene.render.fps = 30
            context.window.scene = scene
        yield
        done = True
    finally:
        if not done:
            if context.scene != previous:
                context.window.scene = previous
            bpy.data.batch_remove(ids=[item for family in families for item in family
                                       if item.as_pointer() not in existing])
            for obj in selected:
                obj.select_set(True)
            context.view_layer.objects.active = active


def import_model(context, item, upgraded, outfit, data, *, separate=True, expressions=True, pair=''):
    if context.mode != 'OBJECT':
        raise ValueError('请先切换回物体模式')
    sources = catalog.parts(item, upgraded, outfit)
    models = [codec.parse(source.read()) for source in sources]
    rigged = any(s.role in ACTOR or any(f.bones for f in m.frames) for s, m in zip(sources, models))
    title = ('精修  ·  ' if upgraded else '原版  ·  ') + item.name
    isolated = 'JS3  /  ' + item.name if separate else None
    with _transaction(context, isolated):
        root = _layer(title, context.scene.collection, 5 if upgraded else 4)
        root['js3_id'] = uuid4().hex
        root['js3_pair'] = pair or root['js3_id']
        root['js3_plan'] = json.dumps(asdict(item), ensure_ascii=False)
        root['js3_outfit'] = outfit
        root['js3_upgraded'] = upgraded
        root['js3_expressions'] = expressions
        root['js3_sources'] = json.dumps([dict(asdict(s), digest=hashlib.sha256(m.raw).hexdigest())
                                          for s, m in zip(sources, models)], ensure_ascii=False)
        garments = {n.lower() for s, m in zip(sources, models) if s.role == 'CLOTH'
                    for n in [s.name, *(t.name + '.xx' for t in m.materials)] if n.lower().startswith('a40_08_')}
        root['js3_garments'] = json.dumps(sorted(garments))
        arm, mappings = None, [None] * len(sources)
        if rigged:
            parts = [(_rig_role(s), m) for s, m in zip(sources, models)]
            if item.kind == 'SUIT' and data and (data / catalog.BASE).is_file():
                # The bare wardrobe pack has no body XX, only garment-specific
                # fragments of the rig. Borrow joints, not geometry or materials.
                base = codec.Pack(data / catalog.BASE)
                if 'a15_01.xx' in base.entries:
                    parts.insert(0, ('BODY', codec.parse(base.read('a15_01.xx'))))
            poses = rig.rest_poses(parts)
            arm, mappings = rig.build(context, root, parts)
            mappings = mappings[-len(sources):]
            for i, pose in enumerate(poses[-len(sources):]):
                if pose:
                    root[f'js3_rest_{i}'] = json.dumps(pose, separators=(',', ':'))
            arm['js3_asset'] = root['js3_id']
        meshes = []
        outerwear = {201, 203}.issubset(catalog.slot(s.name) for s in sources if s.role == 'CLOTH')
        for i, (src, model, mapping) in enumerate(zip(sources, models, mappings)):
            bank = catalog.face_bank(src, data) if expressions and src.role == 'HEAD' else None
            targets = rig.morphs(bank) if bank else None
            meshes.extend(_part(root, src, model, i, arm, mapping, targets, outerwear))
        context.view_layer.update()
        active = None
        if not meshes:
            # EN files describe prop placement, not geometry. Keep their actual
            # transforms and parenting, with axes instead of invented meshes.
            root['js3_nodes_only'] = True
            active = arm or root.all_objects[0]
            for obj in root.all_objects:
                if obj.type == 'EMPTY':
                    obj.empty_display_size = .1
                    obj.show_name = True
        for obj in meshes:
            obj['js3_import_state'] = export.fingerprint(obj)
            if obj.visible_get() and (active is None or len(obj.data.polygons) > len(active.data.polygons)):
                active = obj
        if active is None:
            # Standalone inner layers and fully transparent effect parts remain inspectable.
            for obj in meshes:
                obj.users_collection[0].hide_viewport = False
            context.view_layer.update()
            active = meshes[0]
        root['js3_primary'] = active.name
        activate(context, root)
    return root


def activate(context, root):
    for obj in context.selected_objects:
        obj.select_set(False)
    obj = root.all_objects.get(root.get('js3_primary', ''))
    if not obj or not obj.visible_get():
        obj = next((o for o in root.all_objects if o.type == 'MESH' and o.visible_get()), None)
    if obj:
        obj.select_set(True)
        context.view_layer.objects.active = obj
    context.scene['js3_active'] = root['js3_id']


def current(context):
    obj = context.active_object
    identity = (obj.get('js3_asset') if obj else None) or context.scene.get('js3_active')
    if identity:
        return next((group for group in context.scene.collection.children if group.get('js3_id') == identity), None)
    return None


def switch(context, root, data):
    if context.mode != 'OBJECT':
        raise ValueError('请先切换回物体模式')
    pair = root['js3_pair']
    other = next((c for c in context.scene.collection.children if c != root and c.get('js3_pair') == pair), None)
    if not other:
        item = catalog.Item(**json.loads(root['js3_plan']))
        other = import_model(context, item, not root['js3_upgraded'], root['js3_outfit'], data,
                             separate=False, expressions=root['js3_expressions'], pair=pair)
    other.hide_viewport = other.hide_render = False
    root.hide_viewport = root.hide_render = True
    context.view_layer.update()
    activate(context, other)
    return other


def armature(root):
    if root:
        arm = next((obj for obj in root.objects if obj.type == 'ARMATURE'), None)
        if arm:
            return arm
    raise ValueError('请先导入并选中带骨架的 JS3 角色或衣服')


def apply_shapes(root, raw):
    if not root:
        raise ValueError('请先选择角色或头部')
    sources = json.loads(root['js3_sources'])
    targets = rig.morphs(raw)
    count = 0
    for i, meta in enumerate(sources):
        if meta['role'] != 'HEAD':
            continue
        src = catalog.Source(meta['path'], meta['member'], meta['role'])
        content = src.read()
        if hashlib.sha256(content).hexdigest() != meta['digest']:
            raise ValueError('模型源文件已变化，请重新导入')
        model = codec.parse(content)
        for obj in root.all_objects:
            if obj.get('js3_part') == i and obj.data.shape_keys is None:
                count += rig.bind_morphs(obj, targets, model, obj['js3_frame'], obj['js3_mesh'])
    if not count:
        raise ValueError('没有匹配的新形态键，请检查头部，或关闭自动表情后重新导入')
    return count
