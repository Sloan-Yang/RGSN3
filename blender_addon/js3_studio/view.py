"""Frame the visible asset without selecting sky domes or the entire user's scene."""
import json
from pathlib import Path

import bpy
from mathutils import Vector
import numpy as np

from . import catalog
from .codec import Pack
from .scene import ROT, SCALE


def _from_anchors(item):
    if not item.anchor:
        return None
    archive = Pack(Path(item.path))
    if item.anchor.lower() not in archive.entries:
        return None
    lines = archive.read(item.anchor).lower().splitlines()
    free = []
    for i, line in enumerate(lines[:-4]):
        if b'_n_free' not in line:
            continue
        values = lines[i + 4].split()
        if len(values) >= 3:
            try:
                point = [float(x) for x in values[:3]]
            except ValueError:
                continue
            if np.isfinite(point).all():
                free.append(point)
    if not free:
        return None
    # Use an authored standing position. Even an ordinary room can include
    # background planes thousands of times wider than the navigable interior.
    points = np.array(free)
    middle = np.median(points, axis=0)
    offset = points - middle
    start = np.argmax(offset[:, 2] - offset[:, 0] * .28 - np.abs(offset[:, 1]))
    eye = points[start] + (0., 16., 0.)
    target = middle + (0., 11., 0.)
    if np.linalg.norm((eye - target)[[0, 2]]) < 8.:
        target[2] -= 28.
    return Vector(ROT @ eye * SCALE), Vector(ROT @ target * SCALE)


def _frame(root, item):
    if item.kind == 'MAP':
        anchors = _from_anchors(item)
        if anchors:
            return anchors
    points = [obj.matrix_world @ Vector(p) for obj in root.all_objects
              if obj.type == 'MESH' and obj.visible_get() for p in obj.bound_box]
    if not points and root.get('js3_nodes_only'):
        points = [o.matrix_world.translation for o in root.all_objects if o.type == 'EMPTY']
        for arm in root.objects:
            if arm.type == 'ARMATURE':
                points.extend(bone.head_local for bone in arm.data.bones)
    if not points:
        return None
    box = np.asarray(points)
    if item.kind == 'MAP' and len(points) > 80:
        lo, hi = np.percentile(box, (5, 95), axis=0)
    else:
        lo, hi = box.min(axis=0), box.max(axis=0)
    focus = Vector((lo + hi) / 2)
    size = max(0.05, float(np.max(hi - lo)))
    if item.kind in ('PLAYER', 'NPC', 'CLOTH', 'SUIT', 'BODY', 'HEAD', 'HAIR'):
        return focus + Vector((.19, -1.62, .075)) * size, focus
    return focus + Vector((.81, -1.08, .68)) * size, focus


def areas(context):
    if bpy.app.background or context.screen is None:
        return []
    if context.area and context.area.type == 'VIEW_3D':
        return [context.area]
    # The file selector can use a temporary window, different from the one
    # containing the 3D view that initiated the import.
    return [area for window in context.window_manager.windows if window.scene == context.scene
            for area in window.screen.areas if area.type == 'VIEW_3D'][:1]


def focus(context, root, material=True):
    targets = areas(context)
    if not targets:
        return
    item = catalog.Item(**json.loads(root['js3_plan']))
    frame = _frame(root, item)
    if not frame:
        return
    eye, target = frame
    for area in targets:
        space = area.spaces.active
        region = space.region_3d
        if not region:
            continue
        region.view_perspective = 'PERSP'
        region.view_distance = (eye - target).length
        region.view_rotation = (target - eye).to_track_quat('-Z', 'Y')
        space.lens = 38 if item.kind == 'MAP' else 50
        # Sidebar regions overlap the 3D window. Place a character in the
        # unobscured part of the viewport, without moving the model or origin.
        if item.kind != 'MAP':
            window = next(r for r in area.regions if r.type == 'WINDOW')
            sidebar = next(r for r in area.regions if r.type == 'UI')
            width = max(window.width, window.height, 1)
            if space.show_region_ui and window.width == area.width:
                offset = 36 * region.view_distance * sidebar.width / (width * space.lens)
                target = target + region.view_rotation @ Vector((offset, 0, 0))
        region.view_location = target
        space.clip_start = min(.01, region.view_distance / 100)
        space.clip_end = max(2000., region.view_distance * 10.)
        space.overlay.show_relationship_lines = False
        space.overlay.show_extras = bool(root.get('js3_nodes_only'))
        space.overlay.show_bones = bool(root.get('js3_nodes_only'))
        if material:
            space.shading.type = 'MATERIAL'
            space.shading.use_scene_lights = False
            space.shading.use_scene_world = False
        else:
            space.shading.type = 'SOLID'
            space.shading.color_type = 'TEXTURE'
        area.tag_redraw()
