"""Rebuild selected XX submeshes from Blender's unmodified-by-modifiers data."""

import hashlib
import json
import struct
import zlib

import numpy as np

from . import codec


# Blender metres to DirectX units. Matrices act on column vectors.
_TO_GAME = np.array(((1, 0, 0), (0, 0, 1), (0, -1, 0)), dtype=float) / 0.085


def _array(collection, key, width=1, dtype=np.float32):
    values = np.empty(len(collection) * width, dtype=dtype)
    if len(values):
        collection.foreach_get(key, values)
    return values.reshape(-1, width) if width != 1 else values


def _digest(*arrays):
    h = hashlib.blake2b(digest_size=16)
    for values in arrays:
        h.update(struct.pack('<I', values.nbytes))
        h.update(values)
    return h.hexdigest()


def _skin(obj):
    palette = json.loads(obj.get('js3_palette', '{}'))
    if not palette:
        return None
    groups = {}
    for key, name in palette.items():
        group = obj.vertex_groups.get(name)
        slot = int(key)
        if group is None or not 0 <= slot < 255:
            raise ValueError(f'{obj.name} 的原始蒙皮分组缺失或无效：{name}')
        groups.setdefault(group.index, slot)
    n = len(obj.data.vertices)
    ids = np.full((n, 4), 255, dtype=np.uint8)
    weights = np.zeros((n, 4), dtype=np.float32)
    for i, vertex in enumerate(obj.data.vertices):
        j = 0
        for member in vertex.groups:
            slot = groups.get(member.group)
            if slot is None or member.weight == 0:
                continue
            if j == 4:
                raise ValueError(f'{obj.name} 顶点 {i} 超过 4 个骨骼权重，请先限制总数')
            ids[i, j] = slot
            weights[i, j] = member.weight
            j += 1
    if not np.isfinite(weights).all() or (weights < 0).any():
        raise ValueError(f'{obj.name} 的骨骼权重无效')
    total = weights.sum(axis=1, keepdims=True)
    np.divide(weights, total, out=weights, where=total > 0)
    return ids, weights


class _State:
    """Hash channels separately: a UV edit must not quantize normals or skin."""

    def __init__(self, obj):
        mesh = obj.data
        if len(mesh.vertices) > 65536 or len(mesh.loops) > codec.MAX_INDICES:
            raise ValueError(f'{obj.name} 超过 XX 的顶点或三角形数量限制，请先拆分')
        self.world = np.asarray(obj.matrix_world, dtype=np.float32, order='C')
        points = mesh.shape_keys.reference_key.data if mesh.shape_keys else mesh.vertices
        self.co = _array(points, 'co', 3)
        self.loops = _array(mesh.loops, 'vertex_index', dtype=np.int32)
        self.normals = _array(mesh.corner_normals, 'vector', 3)
        self.uv = {layer.name: _array(layer.uv, 'vector', 2) for layer in mesh.uv_layers
                   if layer.name == 'Albedo' or layer.name.startswith('Extra ')}
        self.skin = _skin(obj)
        starts = _array(mesh.polygons, 'loop_start', dtype=np.int32)
        self.signature = {
            'world': _digest(self.world), 'points': _digest(self.co),
            'linear': _digest(self.world[:, :3].copy()),
            'mirror': bool(np.linalg.det(self.world[:3, :3]) < 0),
            'layout': _digest(self.loops, starts), 'normals': _digest(self.normals),
            'skin': _digest(*self.skin) if self.skin is not None else None,
            **{name: _digest(uv) for name, uv in self.uv.items()},
        }
        if mesh.materials and mesh.materials[0]:
            self.signature['color'] = list(mesh.materials[0].diffuse_color)


def fingerprint(obj) -> str:
    return json.dumps(_State(obj).signature, separators=(',', ':'))


def _triangles(obj, corners):
    mesh = obj.data
    mesh.calc_loop_triangles()
    if len(mesh.loop_triangles) * 3 > codec.MAX_INDICES:
        raise ValueError(f'{obj.name} 三角化后超出 XX 索引数量限制')
    faces = corners[_array(mesh.loop_triangles, 'loops', 3, np.int32)]
    if obj.get('js3_reversed'):
        faces = faces[:, [0, 2, 1]]
    return faces.astype('<u2')


def _split(obj, state, channels):
    """XX has one normal and UV tuple per vertex, Blender has one per corner.

    Keep all original indices (even loose vertices); append only seam copies.
    Tiny differences in Blender's compressed custom normals aren't hard edges.
    """
    loops = state.loops
    count = len(state.co)
    first = np.full(count, -1, dtype=np.int32)
    first[loops] = np.arange(len(loops), dtype=np.int32)
    split = np.zeros(len(loops), dtype=bool)
    for data, tolerance in channels:
        split |= (np.abs(data - data[first[loops]]) > tolerance).any(axis=1)
    if not split.any():
        return first, loops, None
    # Only the minority of loops not represented by their base vertex need
    # deduplication. A key includes every changed channel across every UV set.
    keys = np.column_stack([loops[split], *(a[split] for a, _ in channels)])
    _, selected, inverse = np.unique(keys, axis=0, return_index=True, return_inverse=True)
    if count + len(selected) > 65536:
        raise ValueError(f'{obj.name} 拆分 UV 或法线接缝后超过 65536 个顶点')
    extra = np.flatnonzero(split)[selected]
    corners = loops.copy()
    corners[split] = count + inverse.ravel()
    return np.concatenate((first, extra)), corners, loops[extra]


def _transform(obj, state, bind, records, write_pos, write_normals, src, base):
    # Recompute the inverse bind using edited weights, not the previous ones.
    # Object world includes any transformed rigid parent empties, not modifiers.
    linear = _TO_GAME @ state.world[:3, :3]
    if write_pos:
        world = state.co @ linear.T + _TO_GAME @ state.world[:3, 3]
        local = world - bind[..., :3, 3]
        try:
            pos = np.linalg.solve(bind[..., :3, :3], local[..., None])[..., 0]
        except np.linalg.LinAlgError as error:
            raise ValueError(f'{obj.name} 的绑定矩阵不可逆') from error
        _assign(records['pos'][:len(pos)], pos, 2e-6)
    if write_normals:
        used = src >= 0
        try:
            # Inverse transpose for the object; transpose to undo the bind.
            normals = state.normals[src[used]] @ np.linalg.inv(linear)
        except np.linalg.LinAlgError as error:
            raise ValueError(f'{obj.name} 的缩放为零，无法还原法线') from error
        if bind.ndim == 2:
            normals = normals @ bind[:3, :3]
        else:
            normals = np.einsum('ni,nij->nj', normals, bind[base[used], :3, :3])
        length = np.linalg.norm(normals, axis=1, keepdims=True)
        np.divide(normals, length, out=normals, where=length > 0)
        _assign(records['normal'], normals, 2e-4, used)


def _assign(dest, values, tol, used=None):
    # Besides avoiding floating point drift, this preserves signed zero and
    # untouched components on a mesh where only one vertex was moved.
    original = dest if used is None else dest[used]
    changed = ~np.isclose(original, values, rtol=2e-7, atol=tol)
    np.copyto(original, values, where=changed)
    if used is not None:
        dest[used] = original


def _apply_skin(obj, frame, mesh, state, records):
    n = len(state.co)
    if state.skin is None:
        if frame.bones and n != len(mesh.records):
            raise ValueError(f'{obj.name} 缺少蒙皮分组，不能更改顶点数量')
        return mesh.bones, mesh.weights
    ids, weights = state.skin
    if not set(np.unique(ids)).issubset({255, *(b.slot for b in frame.bones)}):
        raise ValueError(f'{obj.name} 的权重引用了原始骨架之外的骨骼')
    if n == len(mesh.records):
        # Compare by bone ID, since Blender and the source may order groups
        # differently. Keep the original sparse encoding for untouched rows.
        old = np.where(mesh.bones != 255, np.maximum(mesh.weights, 0), 0)
        total = old.sum(axis=1, keepdims=True)
        np.divide(old, total, out=old, where=total > 0)
        residual = old.sum(axis=1) + weights.sum(axis=1)
        for j in range(4):
            match = (ids == mesh.bones[:, j, None]) * weights
            residual -= 2 * np.minimum(old[:, j], match.sum(axis=1))
        changed = residual > 1e-6
    else:
        changed = np.ones(n, dtype=bool)
    records['bones'][changed] = ids[changed]
    records['weights'][changed] = weights[changed, :3]
    return ids, weights


def _mesh(obj, model, frame, mesh, state, before, next_index):
    def changed(key):
        return state.signature.get(key) != before.get(key)

    n = len(state.co)
    old_n = len(mesh.records)
    topology = n != old_n or changed('layout')
    if topology and obj.data.shape_keys:
        raise ValueError(f'{obj.name} 含表情形态键，不能更改顶点或面拓扑')
    skin = changed('skin') or n != old_n
    if before.get('skin') and state.skin is None:
        raise ValueError(f'{obj.name} 缺少导入时的骨骼映射')
    normals = topology or changed('linear') or skin or changed('normals')
    points = topology or changed('world') or skin or changed('points')
    layers = []
    for i in range(1 + len(mesh.extra)):
        name = f'Extra {i}' if i else 'Albedo'
        if name not in state.uv:
            if name in before or n != old_n:
                raise ValueError(f'{obj.name} 缺少原始 UV 层：{name}')
        elif topology or changed(name):
            layers.append((i, state.uv[name]))
    if not (points or normals or layers):
        return None

    records = np.zeros(n, dtype=codec.VERTEX)
    common = min(n, old_n)
    records[:common] = mesh.records[:common]
    if n > old_n:
        if next_index + n - old_n > 2**32:
            raise ValueError(f'{obj.name} 顶点编号溢出')
        records['index'][old_n:] = np.arange(next_index, next_index + n - old_n)
    extra = np.zeros((len(mesh.extra), n, 2), dtype='<f4')
    extra[:, :common] = mesh.extra[:, :common]
    bones, weights = _apply_skin(obj, frame, mesh, state, records) if skin else (mesh.bones, mesh.weights)
    channels = [(uv, 1e-7) for _, uv in layers]
    if normals:
        channels.append((state.normals, 2e-4))
    src, corners, copies = _split(obj, state, channels)
    base = np.arange(n, dtype=np.int32)
    if copies is not None:
        base = np.concatenate((base, copies))
        records = records[base]
        extra = extra[:, base]
    if points or normals:
        bind = codec.skin_matrices(model, frame, bones, weights)
        _transform(obj, state, bind, records, points, normals, src, base)
        if points and copies is not None:
            records['pos'][n:] = records['pos'][copies]
    for i, uv in layers:
        used = src >= 0
        values = uv[src[used]]
        values[:, 1] = 1 - values[:, 1]
        _assign(extra[i - 1] if i else records['uv'], values, 1e-7, used)
    if not all(np.isfinite(a).all() for a in (records['pos'], records['normal'], records['uv'], extra)):
        raise ValueError(f'{obj.name} 存在无效的坐标、法线或 UV')
    faces = _triangles(obj, corners) if topology or copies is not None else mesh.faces
    if 'mirror' in before and changed('mirror'):
        faces = faces[:, [0, 2, 1]]
    block = b''.join((mesh.flags, struct.pack('<II', mesh.material, faces.size),
                      np.ascontiguousarray(faces), struct.pack('<I', len(records)),
                      records, np.ascontiguousarray(extra)))
    return records[:n], block


def _shared(model, frame, changes):
    # This table is shared across material splits. Original files use both
    # zero- and one-based IDs, and split UV seams can repeat an ID.
    table = frame.shared.copy()
    order = np.argsort(table['index'])
    ids = table['index'][order]
    additions = []
    for mesh, records in changes:
        old_n = len(mesh.records)
        if len(records) > old_n:
            additions.append(records[old_n:])
        common = min(len(records), old_n)
        for field in ('pos', 'normal', 'bones', 'weights', 'uv'):
            diff = (records[field][:common] != mesh.records[field][:common]).any(axis=1)
            if not diff.any():
                continue
            values = records[:common][diff]
            idx, first = np.unique(values['index'], return_index=True)
            where = np.searchsorted(ids, idx).clip(max=len(ids) - 1)
            found = ids[where] == idx
            table[field][order[where[found]]] = values[field][first[found]]
    if additions:
        if sum(map(len, additions)) + len(table) > 65535:
            raise ValueError(f'{frame.name} 的跨材质共享顶点表超过 65535，请先拆分网格')
        table = np.concatenate((table, *additions))
    start = frame.shared_offset
    return (start, start + 10 + frame.shared.nbytes,
            b''.join((struct.pack('<H', len(table)), model.raw[start + 2:start + 10], table)))


def _png(rgba):
    def chunk(tag, data):
        checksum = zlib.crc32(data, zlib.crc32(tag))
        return b''.join((struct.pack('>I', len(data)), tag, data, struct.pack('>I', checksum)))

    h, w = rgba.shape[:2]
    header = struct.pack('>2I5B', w, h, 8, 6, 0, 0, 0)
    rows = np.zeros((h, 1 + w * 4), dtype=np.uint8)
    rows[:, 1:] = rgba[::-1].reshape(h, -1)
    return b''.join((b'\x89PNG\r\n\x1a\n', chunk(b'IHDR', header),
                     chunk(b'IDAT', zlib.compress(rows)), chunk(b'IEND', b'')))


def _image_data(texture, image):
    w, h = image.size
    if (w, h) != (texture.width, texture.height) or not (0 < w <= 8192 and 0 < h <= 8192):
        raise ValueError(f'{image.name} 需保持原始贴图尺寸 {texture.width} × {texture.height}')
    if w * h > 16_777_216 or len(image.pixels) != w * h * 4:
        raise ValueError(f'{image.name} 需为不超过 16777216 像素的 RGBA 贴图')
    pixels = np.empty(w * h * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    if not np.isfinite(pixels).all():
        raise ValueError(f'{image.name} 包含无效像素')
    np.clip(pixels, 0, 1, out=pixels)
    pixels *= 255
    rgba = np.rint(pixels, out=pixels).astype('u1').reshape(h, w, 4)
    # Byte-backed images are already in their file's color space. Keep original
    # BMP/TGA headers, origin, padding, footer and any masked BMP signature.
    data = texture.data
    if len(data) >= 54 and data[:2] in (b'BM', b'\0\0') and data[26:28] == b'\x01\0':
        start = struct.unpack_from('<I', data, 10)[0]
        width, height, _, bits, compression = struct.unpack_from('<iiHHI', data, 18)
        channels = bits // 8
        stride = (w * channels + 3) & ~3
        if (width == w and abs(height) == h and bits in (24, 32) and compression == 0
                and start >= 54 and start + h * stride <= len(data)):
            result = bytearray(data)
            rows = np.ndarray((h, w, channels), 'u1', result, start, (stride, channels, 1))
            rows[:] = (rgba if height > 0 else rgba[::-1])[:, :, [2, 1, 0, 3][:channels]]
            return result
    if len(data) >= 18 and data[1:3] == b'\0\x02' and data[16] in (24, 32):
        start = 18 + data[0]
        channels = data[16] // 8
        if struct.unpack_from('<HH', data, 12) == (w, h) and start + w * h * channels <= len(data):
            result = bytearray(data)
            rows = np.ndarray((h, w, channels), 'u1', result, start)
            if data[17] & 32:
                rows = rows[::-1]
            if data[17] & 16:
                rows = rows[:, ::-1]
            rows[:] = rgba[:, :, [2, 1, 0, 3][:channels]]
            return result
    # Refined XX may contain JPEG/PNG under legacy names. Never re-compress
    # a painted texture with a lossy codec or touch a path from the .blend.
    return _png(rgba)


def _diffuse(original, old, new):
    # Blender viewport RGB is linear; XX diffuse values are sRGB, often stored
    # negative. Keep the importer's tint gain where the color was not clipped.
    def srgb(v):
        return v * 12.92 if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055

    result = list(original)
    for i, (value, a, b) in enumerate(zip(original, old, new)):
        if a == b:
            continue
        if i < 3:
            gain = srgb(a) / abs(value) if value and 0 < a < 1 else 1
            b = srgb(b) / gain
        result[i] = float(np.copysign(b, value))
    return tuple(result)


def _appearance(model, obj, before, state, mesh, colors, images):
    old = before.get('color')
    new = state.signature.get('color')
    if old and new and old != new and mesh.material < len(model.materials):
        material = model.materials[mesh.material]
        original = struct.unpack_from('<4f', model.raw, material.offset)
        if obj.data.materials[0].get('js3_material') != mesh.material:
            raise ValueError(f'{obj.name} 的材质已替换，请直接编辑原 XX 材质的视图颜色')
        color = _diffuse(original, old, new)
        if not np.isfinite(color).all() or colors.setdefault(material.offset, color) != color:
            raise ValueError(f'同一 XX 材质的颜色编辑无效或冲突：{material.name}')
    for material in obj.data.materials:
        if not material or not material.node_tree:
            continue
        for node in material.node_tree.nodes:
            if node.type != 'TEX_IMAGE' or not node.image or not node.image.is_dirty:
                continue
            image = node.image
            key = image.get('js3_texture')
            if key in model.textures and images.setdefault(key, image) != image:
                raise ValueError(f'同一贴图存在多个编辑版本：{key}')


def rebuild(model: codec.Model, objects) -> bytes:
    """Patch only edited model ranges; never serialize unknown XX records."""
    seen, groups, colors, images = set(), {}, {}, {}
    for obj in objects:
        fi, mi = obj['js3_frame'], obj['js3_mesh']
        if not 0 <= fi < len(model.frames) or not 0 <= mi < len(model.frames[fi].meshes):
            raise ValueError(f'{obj.name} 的源网格编号无效')
        if (fi, mi) in seen:
            raise ValueError(f'源网格存在多个副本，无法确定导出对象：{obj.name}')
        seen.add((fi, mi))
        groups.setdefault(fi, []).append((obj, mi))

    patches = []
    for fi, group in groups.items():
        frame = model.frames[fi]
        next_index = None
        updates = []
        for obj, mi in group:
            mesh = frame.meshes[mi]
            state = _State(obj)
            before = json.loads(obj.get('js3_import_state', '{}'))
            _appearance(model, obj, before, state, mesh, colors, images)
            if before == state.signature:
                continue
            if next_index is None:
                next_index = max(int(m.index.max(initial=0)) for m in frame.meshes) + 1
                next_index = max(next_index, int(frame.shared['index'].max(initial=0)) + 1)
            result = _mesh(obj, model, frame, mesh, state, before, next_index)
            if result is not None:
                records, block = result
                next_index += max(0, len(records) - len(mesh.records))
                updates.append((mesh, records))
                patches.append((mesh.start, mesh.end, block))
        if updates and len(frame.shared):
            patches.append(_shared(model, frame, updates))
    for start, color in colors.items():
        patches.append((start, start + 16, struct.pack('<4f', *color)))
    for name, image in images.items():
        texture = model.textures[name]
        data = _image_data(texture, image)
        start = texture.offset
        patches.append((start, start + 4, struct.pack('<I', len(data))))
        patches.append((start + 4, start + 4 + len(texture.data), data))
    if not patches:
        return model.raw
    source = memoryview(model.raw)
    parts = []
    at = 0
    for start, end, data in sorted(patches):
        parts.extend((source[at:start], data))
        at = end
    parts.append(source[at:])
    if sum(map(len, parts)) > codec.MAX_ENTRY:
        raise ValueError('导出后 XX 文件超过 256 MiB')
    return b''.join(parts)
