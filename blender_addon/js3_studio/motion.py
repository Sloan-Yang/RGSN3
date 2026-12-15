"""Read JS3 XA banks without expanding unrelated tracks and clips."""

import math
import struct

import numpy as np

from .codec import decode_text


_INVERT = bytes(reversed(range(256)))
_CLIP = struct.Struct('<64sf4xff28x')
_KEY = np.dtype([('frame', '<u4'), ('rotation', '<f4', 4), ('unknown', 'V8'),
                 ('translation', '<f4', 3), ('scale', '<f4', 3)])


class _Reader:
    def __init__(self, raw):
        self.raw = raw
        self.pos = 0

    def skip(self, size):
        start = self.pos
        self.pos += size
        if self.pos > len(self.raw):
            raise ValueError(f'XA 数据不完整，偏移 0x{start:X}')
        return start

    def u32(self):
        return struct.unpack_from('<I', self.raw, self.skip(4))[0]

    def count(self, limit):
        n = self.u32()
        if n > limit:
            raise ValueError(f'XA 数据数量异常：{n} > {limit}')
        return n

    def name(self):
        n = self.count(4096)
        start = self.skip(n)
        return decode_text(self.raw[start:self.pos].translate(_INVERT)).lower()

    def array(self, dtype, count):
        start = self.skip(count * np.dtype(dtype).itemsize)
        return np.frombuffer(self.raw, dtype, count, start)


def _header(r):
    version = r.u32()
    if version not in (2, 3):
        raise ValueError(f'不支持 XA 版本 {version}')
    count = 512 if version == 2 else 1024
    r.skip(1)
    if r.raw[r.skip(1)]:
        for _ in range(r.count(16384)):
            r.name()
            r.skip(72 * r.count(1_000_000))
    start = r.skip(4)
    if r.raw[start:r.pos] != b'\0\0\0\1':
        # Some scene banks store light/UV sections before the clip table.
        # The first clip is the inverted Shift-JIS name 初期状態.
        marker = b'\1' + '初期状態'.encode('cp932').translate(_INVERT) + b'\xff'
        offset = r.raw.find(marker, start)
        if offset < 0:
            raise ValueError('此 XA 没有可识别的骨骼动作段')
        r.pos = offset + 1
    return r.skip(count * _CLIP.size), count


def _clip(raw, start, slot):
    label, speed, first, last = _CLIP.unpack_from(raw, start + slot * _CLIP.size)
    name = label.partition(b'\xff')[0].translate(_INVERT).decode('cp932', 'replace')
    return name, speed, first, last


def clips(raw):
    start, count = _header(_Reader(raw))
    result = []
    for slot in range(count):
        name, _, first, last = _clip(raw, start, slot)
        if name or last > first:
            result.append((slot, name or f'动作 {slot}'))
    return result


def tracks(raw, slot, wanted, *, optional=False):
    r = _Reader(raw)
    start, count = _header(r)
    if not 0 <= slot < count:
        if optional:
            return None
        raise ValueError(f'XA 动作序号超出范围：{slot}')
    name, speed, first, last = _clip(raw, start, slot)
    if not name and last == first:
        if optional:
            return None
        raise ValueError(f'XA 动作槽 {slot} 为空')
    if not (math.isfinite(speed) and 0 <= first <= last <= 2_000_000):
        raise ValueError(f'XA 动作槽 {slot} 的时间范围无效')
    result = {}
    for _ in range(r.count(8192)):
        key = r.name()
        size = r.count(2_000_000)
        r.skip(4)
        keys = r.array(_KEY, size)
        if size and key in wanted:
            times = keys['frame']
            if np.any(times[1:] < times[:-1]):
                raise ValueError(f'XA 轨道 {key} 帧顺序错误')
            # Keep a bracketing key on either side for fractional/sparse clips.
            lo = max(0, times.searchsorted(first, side='right') - 1)
            hi = times.searchsorted(last, side='right') + 1
            segment = keys[lo:hi]
            if not all(np.isfinite(segment[field]).all() for field in ('rotation', 'translation', 'scale')):
                raise ValueError(f'XA 轨道 {key} 含无效变换')
            result[key] = segment
    if r.pos != len(raw):
        raise ValueError('XA 骨骼动作段长度不符')
    return first, last, min(4.0, max(0.25, speed)), result


def _compact_morphs(shapes):
    """A remeshed face bank has direct XX indices and no patch/track tables."""
    parts = {}
    for name, neutral in shapes.items():
        if not name.startswith('00_'):
            continue
        key = name[3:]
        face = key == 'kao'
        x, y, z = neutral.T
        eyes = (y > 18.15) & (y < 18.85) & (z > .65) if face else None
        lips = (y < 18.12) & (z > .81) & (np.abs(x) < .39) if face else None
        part = 'o01_' + key
        for region, mask, rest, options in (
            ('眼部', eyes, '09_', ('00_',)),
            ('嘴部', lips, '00_', ('o09_', '10_')),
        ):
            if not face and region == '嘴部' and key != 'kutibiru':
                continue
            if rest + key not in shapes:
                continue
            targets = {tag + key: shapes[tag + key] for tag in options if tag + key in shapes}
            if not targets:
                continue
            base = shapes[rest + key]
            if len(base) != len(neutral) or any(len(v) != len(base) for v in targets.values()):
                raise ValueError(f'精修表情顶点数不一致：{key}')
            ids = np.flatnonzero(mask) if mask is not None else np.arange(len(base))
            parts.setdefault(part, []).append((region, (ids, ids), base, targets))
    return parts


def morphs(raw):
    """Resolve face tracks by their XA patch and vertex correspondence tables."""
    r = _Reader(raw)
    r.skip(8)
    if raw[:8] != b'\3\0\0\0\0\0\0\1':
        raise ValueError('不支持此 XA 表情库')
    patches = {}
    for _ in range(r.count(512)):
        r.skip(1)
        size = r.count(65536)
        indices = r.array('<u2', size * 2).reshape(2, size)
        patches[r.name()] = indices
    shapes = {}
    for _ in range(r.count(4096)):
        size = r.count(65536)
        positions = r.array('<f4', size * 3).reshape(size, 3)
        if not np.isfinite(positions).all():
            raise ValueError('XA 表情库含无效顶点坐标')
        r.skip(size * 12)  # normals
        shapes[r.name()] = positions
    if '00_kao' not in shapes:
        raise ValueError('XA 表情库缺少面部基准')
    if not patches and r.pos == len(raw):
        return _compact_morphs(shapes)
    parts = {}
    for _ in range(r.count(4096)):
        part, patch = r.name(), r.name()
        names = {}
        for _ in range(r.count(4096)):
            r.skip(1)
            time = r.u32()
            r.skip(1)
            names[time] = r.name()
        kind = r.u32()
        # The XX has open eyes (frame 9), but a closed mouth (frame 0).
        # The same target name can drive two independent regions of the face.
        rest = names.get(9 if kind == 3 else 0)
        if patch not in patches or rest not in shapes:
            continue
        region = {3: '眼部', 5: '嘴部'}.get(kind, '表情')
        targets = {name: shapes[name] for name in names.values() if name != rest and name in shapes}
        parts.setdefault(part, []).append((region, patches[patch], shapes[rest], targets))
    return parts
