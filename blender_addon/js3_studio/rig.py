"""Editable JS3 armatures, XX skinning, facial patches and XA pose actions."""

import json
import math

import numpy as np

from . import motion
from .codec import bind_matrices


_SPACE = np.array(((1, 0, 0), (0, 0, -1), (0, 1, 0)), dtype=float) * 0.085
_ROLES = {'PLAYER': '玩家', 'BODY': '身体', 'HEAD': '面部', 'HAIR': '头发',
          'CLOTH': '服装', 'HEAD_CLOTH': '头饰', 'OTHER': '模型'}


def _shared_source(role, key):
    return role in ('BODY', 'PLAYER') or (
        role == 'HEAD' and (key.startswith('ac01_n_') or key == 's01_j_kuchtop_01'))


def _shared_target(role, frame, key):
    return (role in ('CLOTH', 'HEAD_CLOTH') and not frame.meshes
            and key.startswith(('a01_', 'ac01_n_')))


def apply_rest(model, overrides):
    """Rebuild the exact same skin palette for import and inverse export."""
    if not overrides:
        return
    for i, frame in enumerate(model.frames):
        if str(i) in overrides:
            frame.world = np.asarray(overrides[str(i)], dtype=np.float32).reshape(4, 4)
        elif frame.parent is not None:
            frame.world = model.frames[frame.parent].world @ frame.local


def rest_poses(parts):
    # Some sleeves are authored arms down, whereas the base rig is a T pose.
    # Matching bone names is insufficient: their bind transforms differ too.
    shared = {}
    result = []
    for role, model in parts:
        overrides = {}
        for i, frame in enumerate(model.frames):
            key = frame.name.lower()
            if _shared_source(role, key):
                shared[key] = frame.world
            elif _shared_target(role, frame, key) and key in shared:
                overrides[str(i)] = shared[key].ravel().tolist()
        apply_rest(model, overrides)
        result.append(overrides)
    return result


def _edit_bones(data, parts):
    from mathutils import Vector

    collections = {}
    mappings = []
    shared = {}
    for role, model in parts:
        mount = shared.get('a01_j_neck_02') if role in ('HEAD', 'HAIR', 'HEAD_CLOTH') else None
        names, by_name = [], {}
        # The first joint child usually points down the anatomical chain;
        # +Y, +/-X and +Z are all used as the long axis in these models.
        directions = {}
        for frame in model.frames:
            parent = frame.parent
            if parent is not None and parent not in directions and '_j_' in frame.name.lower():
                direction = _SPACE @ (frame.world[:3, 3] - model.frames[parent].world[:3, 3])
                length = np.linalg.norm(direction)
                if 0.004 < length < 0.55:
                    directions[parent] = direction
        for index, frame in enumerate(model.frames):
            key = frame.name.lower()
            link = _shared_target(role, frame, key)
            name = shared.get(key) if link else None
            if name is None:
                bone = data.edit_bones.new(frame.name or f'节点 {index}')
                name = bone.name
                parent = names[frame.parent] if frame.parent is not None else mount
                if parent is not None:
                    bone.parent = data.edit_bones[parent]
                # A head XX is already in body bind space. Parenting its root
                # without moving the head implements the inverse-neck mount.
                head = _SPACE @ frame.world[:3, 3]
                basis = _SPACE @ frame.world[:3, :3]
                direction = directions.get(index)
                if direction is None:
                    direction = Vector(basis[:, 1]).normalized() * 0.022
                    if direction.length == 0:
                        direction = Vector((0, 0, 0.022))
                bone.head = head
                bone.tail = Vector(head) + Vector(direction)
                roll = Vector(basis[:, 2])
                if abs(roll.normalized().dot(bone.y_axis)) > 0.99:
                    roll = Vector(basis[:, 0])
                bone.align_roll(roll)
                label = '辅助节点' if frame.meshes or key in ('scene_root', 'all_root') else _ROLES[role]
                if label not in collections:
                    collections[label] = data.collections.new(label)
                collections[label].assign(bone)
                if _shared_source(role, key):
                    shared[key] = name
            names.append(name)
            by_name[key] = name
        mappings.append((names, by_name))
    if '辅助节点' in collections and len(collections) > 1:
        collections['辅助节点'].is_visible = False
    return mappings


def build(context, collection, parts):
    import bpy

    if context.mode != 'OBJECT':
        bpy.ops.object.mode_set(mode='OBJECT')
    for obj in context.selected_objects:
        obj.select_set(False)
    data = bpy.data.armatures.new('JS3 骨架')
    data.display_type = 'STICK'
    armature = bpy.data.objects.new(data.name, data)
    collection.objects.link(armature)
    armature.show_in_front = False
    armature.select_set(True)
    context.view_layer.objects.active = armature
    bpy.ops.object.mode_set(mode='EDIT')
    try:
        mappings = _edit_bones(data, parts)
    finally:
        bpy.ops.object.mode_set(mode='OBJECT')

    # Use the actual Blender rest axes, including edit-mode roll rounding.
    # Source names and conversion data live on bones, not in a Python cache:
    # renamed / suffixed bones and reopened .blend files can still receive XA.
    for (role, model), (names, _) in zip(parts, mappings):
        for name, frame in zip(names, model.frames):
            bone = data.bones[name]
            if 'js3_track' in bone:
                continue
            axes = np.asarray(bone.matrix_local)[:3, :3].T @ _SPACE @ frame.world[:3, :3]
            bone['js3_track'] = frame.name.lower()
            bone['js3_role'] = role
            bone['js3_axes'] = axes.ravel().tolist()
            bone['js3_local'] = frame.local.ravel().tolist()
    return armature, mappings


def _weights(obj, mesh, palette):
    # Multiple source slots may resolve to the same deform bone. Batch exact
    # weights (especially rigid islands), adding any repeated influences.
    groups = {}
    indices = np.full(256, -1, dtype=np.int32)
    for slot, name in palette.items():
        if name not in groups:
            groups[name] = obj.vertex_groups.new(name=name).index
        indices[slot] = groups[name]
    ids = indices[mesh.bones]
    weights = mesh.weights
    active = np.where((ids >= 0) & (weights > 0), weights, 0)
    total = active.sum(axis=1)
    rows, cols = np.nonzero(active)
    if len(rows):
        groups = ids[rows, cols]
        values = active[rows, cols] / total[rows]
        order = np.lexsort((values, groups))
        groups, values, rows = groups[order], values[order], rows[order]
        ends = np.flatnonzero((groups[1:] != groups[:-1]) | (values[1:] != values[:-1])) + 1
        start = 0
        for end in np.append(ends, len(rows)):
            group = obj.vertex_groups[int(groups[start])]
            group.add(rows[start:end].tolist(), float(values[start]), 'ADD')
            start = end
    return np.flatnonzero(total == 0).tolist()


def bind(obj, armature, mapping, model, frame_index, mesh_index):
    names, by_name = mapping
    frame = model.frames[frame_index]
    mesh = frame.meshes[mesh_index]
    palette = {b.slot: by_name[b.name.lower()] for b in frame.bones
               if b.slot < 255 and b.name.lower() in by_name}
    if palette:
        obj['js3_palette'] = json.dumps(palette, ensure_ascii=False)
        rigid = _weights(obj, mesh, palette)
    else:
        rigid = range(len(mesh.pos))
    if rigid:
        name = names[frame_index]
        group = obj.vertex_groups.get(name) or obj.vertex_groups.new(name=name)
        group.add(rigid, 1.0, 'REPLACE')
    obj.parent = armature
    obj.modifiers.new('JS3 蒙皮', 'ARMATURE').object = armature


def bind_morphs(obj, targets, model, frame_index, mesh_index):
    frame = model.frames[frame_index]
    patches = targets.get(frame.name.lower())
    if not patches:
        return 0
    mesh = frame.meshes[mesh_index]
    base = np.empty((len(mesh.pos), 3), dtype=np.float32)
    obj.data.vertices.foreach_get('co', base.ravel())
    transform = bind_matrices(model, frame_index, mesh_index)[..., :3, :3]
    added = 0
    coords = base.copy()
    for region, (source, shape), neutral, keys in patches:
        if not len(source) or not keys:
            continue
        # Correspondence is by original XX index, not vertex order; a seam
        # can have several vertices with the same source index.
        remap = np.full(int(source.max()) + 1, -1, dtype=np.int32)
        remap[source] = shape
        rows = np.flatnonzero(mesh.index < len(remap))
        ids = remap[mesh.index[rows]]
        valid = (ids >= 0) & (ids < len(neutral))
        rows, ids = rows[valid], ids[valid]
        if not len(rows):
            continue
        axes = _SPACE @ (transform[rows] if transform.ndim == 3 else transform)
        origin = neutral[ids]
        for name, points in keys.items():
            if len(points) != len(neutral):
                continue
            delta = points[ids] - origin
            squared = np.einsum('ij,ij->i', delta, delta)
            keep = (squared > 1e-12) & (squared < 0.36)
            if not keep.any():
                continue
            if obj.data.shape_keys is None:
                obj.shape_key_add(name='Basis', from_mix=False)
            label = region
            if region == '眼部' and name.startswith('00_'):
                label = '眨眼'
            elif region == '嘴部' and name.startswith('o09_'):
                label = '张嘴'
            elif region == '嘴部' and name.startswith('10_'):
                label = '微笑'
            key = obj.shape_key_add(name=f'{label} · {name}', from_mix=False)
            # Blender 5.2 initializes new keys at full strength. A bank contains
            # mutually exclusive poses, not additive corrections to the Basis.
            key.value = 0.0
            offset = np.einsum('...ij,...j->...i', axes, delta)
            changed = rows[keep]
            coords[changed] += offset[keep]
            key.data.foreach_set('co', coords.ravel())
            coords[changed] = base[changed]
            added += 1
    return added


def morphs(raw: bytes):
    return motion.morphs(raw)


def clips(raw: bytes):
    return motion.clips(raw)


def _pose(key):
    from mathutils import Quaternion, Vector

    x, y, z, w = key['rotation']
    rotation = Quaternion((w, x, y, z))
    if rotation.magnitude > 0.001:
        rotation.normalize()
    else:
        rotation.identity()
    return Vector(key['translation']), rotation, Vector(key['scale'])


def _sample(keys, times):
    indices = keys['frame']
    for time, index in zip(times, indices.searchsorted(times, side='right')):
        i = max(0, index - 1)
        translation, rotation, scale = _pose(keys[i])
        if i < len(keys) - 1 and indices[i] < time:
            amount = (time - indices[i]) / (indices[i + 1] - indices[i])
            t, q, s = _pose(keys[i + 1])
            translation = translation.lerp(t, amount)
            rotation = rotation.slerp(q, amount)
            scale = scale.lerp(s, amount)
        yield translation, rotation, scale


def _channels(bone, keys, times):
    from mathutils import Matrix

    axes = Matrix(np.asarray(bone['js3_axes']).reshape(3, 3)).to_4x4()
    local = Matrix(np.asarray(bone['js3_local']).reshape(4, 4))
    # XA stores absolute local transforms. Blender expects pose deltas in the
    # edit bone's local basis: axes @ inverse(bind) @ animated @ inverse(axes).
    # This preserves the parent's motion, including an attached neck mount.
    try:
        left = axes @ local.inverted()
        right = axes.inverted()
    except ValueError as error:
        raise ValueError(f'骨骼 {bone.name} 的绑定矩阵不可逆') from error
    channels = np.empty((len(times), 10), dtype=np.float32)
    previous = None
    for row, pose in zip(channels, _sample(keys, times)):
        basis = left @ Matrix.LocRotScale(*pose) @ right
        t, q, s = basis.decompose()
        if previous is not None and previous.dot(q) < 0:
            q.negate()
        previous = q
        row[:3], row[3:7], row[7:] = t, q, s
    if not np.isfinite(channels).all():
        raise ValueError(f'骨骼 {bone.name} 的动作变换无效')
    return channels


def _curves(bag, pose_bone, frames, channels, linear):
    points = np.empty((len(frames), 2), dtype=np.float32)
    points[:, 0] = frames
    for prop, values in (('location', channels[:, :3]), ('rotation_quaternion', channels[:, 3:7]),
                         ('scale', channels[:, 7:])):
        path = pose_bone.path_from_id(prop)
        for index, component in enumerate(values.T):
            curve = bag.fcurves.new(path, index=index, group_name=pose_bone.name)
            count = 1 if (component == component[0]).all() else len(frames)
            points[:count, 1] = component[:count]
            curve.keyframe_points.add(count)
            curve.keyframe_points.foreach_set('co', points[:count].ravel())
            curve.keyframe_points.foreach_set('interpolation', linear[:count])
            curve.update()


def _timeline(bank, fps, duration):
    import bpy

    first, last, speed, _ = bank
    # In JS3 speed multiplies the duration, not the playback rate. Secondary
    # clothing tracks have their own clock but start with the actor's clip.
    span = duration * 30 / speed
    end = last if span >= last - first - 1e-6 else first + span
    if end == first:
        times = np.array([first])
    else:
        times = np.r_[first, np.arange(math.floor(first) + 1, math.ceil(end)), end]
    frames = 1 + (times - first) * (speed * fps / 30)
    linear = bpy.types.Keyframe.bl_rna.properties['interpolation'].enum_items['LINEAR'].value
    return times, frames, np.full(len(times), linear, dtype=np.int32)


def animate(context, armature, raw: bytes, slot: int, name: str, garments=()):
    import bpy
    from mathutils import Matrix

    bones = [(pb, pb.bone.get('js3_track')) for pb in armature.pose.bones if 'js3_track' in pb.bone]
    primary = motion.tracks(raw, slot, {key for _, key in bones})
    first, last, speed, tracks = primary
    if not tracks:
        raise ValueError(f'XA 动作槽 {slot} 没有与当前骨架匹配的轨道')
    duration = (last - first) * speed / 30
    cloth = {key for pb, key in bones if pb.bone['js3_role'] in ('CLOTH', 'HEAD_CLOTH')}
    secondary = {}
    for source in garments:
        bank = motion.tracks(source, slot, cloth, optional=True)
        if bank:
            secondary.update(dict.fromkeys(bank[3], bank))

    jobs = []
    samples = 0
    for pb, key in bones:
        bank = secondary.get(key) if pb.bone['js3_role'] in ('CLOTH', 'HEAD_CLOTH') else None
        if bank or key in tracks:
            bank = bank or primary
            jobs.append((pb, key, bank))
            samples += math.ceil(min(bank[1] - bank[0], duration * 30 / bank[2])) + 2
    # A sparse or corrupt source can expand to ten native keys per sample.
    if samples > 250_000:
        raise ValueError('XA 动作槽的关键帧数量超过限制')

    scene = context.scene
    fps = scene.render.fps / scene.render.fps_base
    end_frame = max(1, 1 + math.ceil(duration * fps - 1e-5))
    action = bpy.data.actions.new(name=name or f'JS3 动作 {slot}')
    prepared = False
    try:
        target = action.slots.new('OBJECT', armature.name)
        strip = action.layers.new('JS3 动作').strips.new(type='KEYFRAME')
        bag = strip.channelbags.new(target)
        timelines = {}
        for pb, key, bank in jobs:
            clock = bank[:3]
            if clock not in timelines:
                timelines[clock] = _timeline(bank, fps, duration)
            times, frames, linear = timelines[clock]
            channels = _channels(pb.bone, bank[3][key], times)
            _curves(bag, pb, frames, channels, linear)
        action['js3_slot'] = slot
        action.use_fake_user = True
        action.use_frame_range = True
        action.frame_start = 1
        action.frame_end = end_frame
        prepared = True
    finally:
        if not prepared:
            bpy.data.actions.remove(action)

    animation = armature.animation_data_create()
    if animation.action and 'js3_slot' in animation.action:
        # An action with fewer tracks must not inherit the previous pose.
        animation.action = None
        rest = Matrix.Identity(4)
        for pb, _ in bones:
            pb.matrix_basis = rest
    for pb, _, _ in jobs:
        pb.rotation_mode = 'QUATERNION'
    animation.action = action
    animation.action_slot = target
    scene.frame_start = 1
    scene.frame_end = end_frame
    scene.frame_set(1)
    return end_frame
