"""JS3 PP archives and XX v1. Keep source slices for lossless partial edits."""

from dataclasses import dataclass
import os
from pathlib import Path
import struct

import numpy as np


MAX_ENTRY = 256 << 20
MAX_INDICES = 6_000_000
_MASK = 0xDE022C34
_ENTRY = struct.Struct('<260sII')
_U32 = struct.Struct('<I')
_INVERT = bytes(reversed(range(256)))


def decode_text(raw: bytes) -> str:
    raw = raw.partition(b'\0')[0]
    for encoding in ('utf-8', 'gbk', 'cp932'):
        try:
            return raw.decode(encoding)
        except UnicodeDecodeError:
            continue
    return raw.decode('gbk', errors='replace')


def _stream(start, delta, period, dtype):
    steps = np.arange(period, dtype=dtype)[:, None]
    return (steps * np.asarray(delta, dtype) + np.asarray(start, dtype)).view('u1').ravel()


# Keys advance independently in eight-byte blocks. The data key wraps after
# 32768 blocks because all four of its 16-bit increments are even.
_DIRECTORY = _stream((52, 44, 2, 222, 182, 107, 41, 8),
                     (58, 227, 135, 194, 189, 30, 166, 254), 256, 'u1')
_DATA = _stream((358, 164, 43, 411), (156, 54, 30, 232), 32768, '<u2')


def _xor(block, key):
    data = np.frombuffer(block, dtype='u1')
    stop = len(data) - (len(data) % 2 if key is _DATA else 0)
    split = stop - stop % len(key)
    data[:split].reshape(-1, len(key))[:] ^= key
    data[split:stop] ^= key[:stop - split]


def _read(file, length):
    block = bytearray(length)
    if file.readinto(block) != length:
        raise ValueError(f'资源包不完整：{file.name}')
    return block


@dataclass(slots=True, frozen=True)
class Entry:
    name: str
    size: int
    offset: int


class Pack:
    def __init__(self, path: Path):
        self.path = Path(path)
        self.entries: dict[str, Entry] = {}
        with self.path.open('rb') as file:
            size = os.fstat(file.fileno()).st_size
            version, masked = struct.unpack('<cI', _read(file, 5))
            count = masked ^ _MASK
            first = count * _ENTRY.size + 9
            if version != b'7' or count > 65536 or first > size:
                raise ValueError(f'不是有效的 JS3 资源包：{self.path.name}')
            directory = _read(file, first - 9)
            if _U32.unpack(_read(file, 4))[0] ^ _MASK != first:
                raise ValueError(f'资源包目录结束标记错误：{self.path.name}')
        _xor(directory, _DIRECTORY)
        for raw, length, offset in _ENTRY.iter_unpack(directory):
            name = decode_text(raw)
            if not name or offset < first or offset + length > size:
                raise ValueError(f'{self.path.name} 中的条目范围无效：{name}')
            if name.lower() in self.entries:
                raise ValueError(f'{self.path.name} 包含同名条目：{name}')
            self.entries[name.lower()] = Entry(name, length, offset)

    def read(self, key: str, limit: int | None = None) -> bytes:
        entry = self.entries.get(key.lower())
        if entry is None:
            raise ValueError(f'{self.path.name} 中缺少 {key}')
        if entry.size > MAX_ENTRY:
            raise ValueError(f'{key} 超过单文件读取上限 256 MiB')
        if limit is not None and limit < 0:
            raise ValueError('读取长度不能为负数')
        length = entry.size if limit is None else min(entry.size, limit)
        with self.path.open('rb') as file:
            file.seek(entry.offset)
            # A final odd byte is plaintext only at the true end of a member.
            data = _read(file, min(entry.size, length + length % 2))
        _xor(data, _DATA)
        return bytes(memoryview(data)[:length])


def write_pack(path: Path, files: dict[str, bytes]) -> None:
    count = len(files)
    if count > 65536:
        raise ValueError('资源包条目超过 65536')
    directory = bytearray(count * _ENTRY.size)
    first = offset = len(directory) + 9
    seen = set()
    for i, (name, data) in enumerate(files.items()):
        if not name or '\0' in name or name.lower() in seen:
            raise ValueError(f'资源包内文件名无效或重复：{name}')
        seen.add(name.lower())
        try:
            raw = name.encode('gbk')
        except UnicodeEncodeError:
            raw = name.encode()
        if decode_text(raw) != name:
            raw = name.encode()
        if len(raw) > 260 or len(data) > MAX_ENTRY or offset + len(data) > 0xFFFFFFFF:
            raise ValueError(f'文件名或数据长度超过 PP 格式限制：{name}')
        _ENTRY.pack_into(directory, i * _ENTRY.size, raw, len(data), offset)
        offset += len(data)
    _xor(directory, _DIRECTORY)
    with Path(path).open('xb') as file:
        file.write(struct.pack('<cI', b'7', count ^ _MASK))
        file.write(directory)
        file.write(_U32.pack(first ^ _MASK))
        for raw in files.values():
            view = memoryview(raw)
            for start in range(0, len(view), len(_DATA)):
                chunk = bytearray(view[start:start + len(_DATA)])
                _xor(chunk, _DATA)
                file.write(chunk)


VERTEX = np.dtype([('index', '<u4'), ('pos', '<f4', 3), ('weights', '<f4', 3),
                   ('bones', 'u1', 4), ('normal', '<f4', 3), ('uv', '<f4', 2)])


@dataclass(slots=True)
class Mesh:
    flags: bytes
    material: int
    faces: np.ndarray
    records: np.ndarray
    weights: np.ndarray
    extra: np.ndarray
    start: int
    end: int

    @property
    def pos(self):
        return self.records['pos']

    @property
    def normal(self):
        return self.records['normal']

    @property
    def uv(self):
        return self.records['uv']

    @property
    def index(self):
        return self.records['index']

    @property
    def bones(self):
        return self.records['bones']


@dataclass(slots=True)
class Bone:
    name: str
    slot: int
    inverse: np.ndarray


@dataclass(slots=True)
class Frame:
    name: str
    parent: int | None
    local: np.ndarray
    world: np.ndarray
    meshes: list[Mesh]
    bones: list[Bone]
    shared: np.ndarray | None
    shared_offset: int


@dataclass(slots=True)
class Material:
    name: str
    diffuse: tuple
    ambient: tuple
    specular: tuple
    emissive: tuple
    power: float
    textures: tuple
    flags: bytes
    offset: int


@dataclass(slots=True)
class Texture:
    name: str
    width: int
    height: int
    kind: int
    data: memoryview
    offset: int


@dataclass(slots=True)
class Model:
    raw: bytes
    frames: list[Frame]
    materials: list[Material]
    textures: dict[str, Texture]


class _Reader:
    def __init__(self, data):
        self.data = memoryview(data)
        self.pos = 0
        self.mesh_count = 0

    def take(self, size):
        start = self.pos
        self.pos += size
        if self.pos > len(self.data):
            raise ValueError(f'XX 文件不完整，偏移 {start:#x} 需要 {size} 字节')
        return self.data[start:self.pos]

    def number(self, size=4):
        return int.from_bytes(self.take(size), 'little')

    def count(self, limit, label):
        n = self.number()
        if n > limit:
            raise ValueError(f'{label}超出范围（{n} > {limit}），偏移 {self.pos - 4:#x}')
        return n

    def name(self):
        raw = self.take(self.count(4096, '字符串长度'))
        return decode_text(bytes(raw).translate(_INVERT))

    def matrix(self):
        # DirectX row vectors -> column vectors; translation in the last column.
        matrix = np.frombuffer(self.take(64), '<f4').reshape(4, 4).T
        if not np.isfinite(matrix).all():
            raise ValueError(f'矩阵数值无效，偏移 {self.pos - 64:#x}')
        return matrix

    def mesh(self, layers):
        start = self.pos
        flags = bytes(self.take(16))
        material = self.number()
        count = self.count(MAX_INDICES, '三角形索引数量')
        if count % 3:
            raise ValueError(f'三角形索引不完整，偏移 {start:#x}')
        faces = np.frombuffer(self.take(count * 2), '<u2').reshape(-1, 3)
        n = self.count(65536, '顶点数量')
        if count and faces.max() >= n:
            raise ValueError(f'三角形索引越界，偏移 {start:#x}')
        records = np.frombuffer(self.take(n * VERTEX.itemsize), VERTEX)
        extra = np.frombuffer(self.take(n * layers * 8), '<f4').reshape(layers, n, 2)
        weights = np.empty((n, 4), dtype=np.float32)
        weights[:, :3] = records['weights']
        weights[:, 3] = np.maximum(0, 1 - records['weights'].sum(axis=1))
        if not all(np.isfinite(a).all() for a in (records['pos'], records['normal'],
                                                  records['uv'], weights, extra)):
            raise ValueError(f'网格数值无效，偏移 {start:#x}')
        return Mesh(flags, material, faces, records, weights, extra, start, self.pos)

    def frame(self, frames, parent=None, depth=0):
        if depth > 256 or len(frames) >= 65536:
            raise ValueError('XX 节点层级或数量异常')
        name = self.name()
        children = self.count(65535, '子节点数量')
        local = self.matrix()
        world = local if parent is None else frames[parent].world @ local
        if not np.isfinite(world).all():
            raise ValueError(f'{name} 的世界矩阵数值无效')
        self.take(16)
        count = self.count(16384, '网格数量')
        self.mesh_count += count
        if self.mesh_count > 65536:
            raise ValueError('XX 网格总数异常')
        self.take(40)
        meshes, bones = [], []
        shared, offset = None, 0
        if count:
            layers = self.number(1)
            meshes = [self.mesh(layers) for _ in range(count)]
            offset = self.pos
            n = self.number(2)
            self.take(8)
            shared = np.frombuffer(self.take(n * VERTEX.itemsize), VERTEX)
            for _ in range(self.count(4096, '骨骼数量')):
                bones.append(Bone(self.name(), self.count(4096, '骨骼索引'), self.matrix()))
        index = len(frames)
        frames.append(Frame(name, parent, local, world, meshes, bones, shared, offset))
        for _ in range(children):
            self.frame(frames, index, depth + 1)

    def material(self):
        name = self.name()
        offset = self.pos
        values = struct.unpack('<17f', self.take(68))
        if not np.isfinite(values).all():
            raise ValueError(f'材质参数无效：{name}')
        colors = [tuple(map(abs, values[i:i + 4])) for i in range(0, 16, 4)]
        textures = []
        for _ in range(4):
            textures.append(self.name().lower())
            self.take(16)
        return Material(name, *colors, values[-1], tuple(textures), bytes(self.take(88)), offset)

    def texture(self):
        name = self.name()
        self.take(4)
        width, height = self.number(), self.number()
        self.take(16)
        kind = self.number()
        self.take(1)
        offset = self.pos
        data = self.take(self.count(128 << 20, '贴图长度'))
        return Texture(name, width, height, kind, data, offset)


def parse(raw: bytes) -> Model:
    if len(raw) > MAX_ENTRY:
        raise ValueError('XX 文件超过 256 MiB')
    r = _Reader(raw)
    version = r.number()
    if version != 1:
        raise ValueError(f'暂不支持 XX 版本 {version}')
    r.take(22)
    frames = []
    r.frame(frames)
    r.take(4)
    materials = [r.material() for _ in range(r.count(16384, '材质数量'))]
    textures = {}
    for _ in range(r.count(16384, '贴图数量')):
        texture = r.texture()
        textures[texture.name.lower()] = texture
    if r.pos != len(raw):
        raise ValueError(f'XX 文件尾部仍有 {len(raw) - r.pos} 个字节')
    return Model(raw, frames, materials, textures)


def skin_matrices(model, frame, bones, weights):
    if not frame.bones:
        return frame.world
    by_name = {f.name.lower(): f for f in model.frames}
    palette = np.zeros((256, 4, 4), dtype=np.float32)
    valid = np.zeros(256, dtype=bool)
    for bone in frame.bones:
        target = by_name.get(bone.name.lower())
        if target is not None and bone.slot < 255:
            palette[bone.slot] = target.world @ bone.inverse
            valid[bone.slot] = True
    active = np.where(valid[bones] & (weights > 0), weights, 0)
    total = active.sum(axis=1)
    active /= np.where(total > 0, total, 1)[:, None]
    matrices = np.einsum('ni,nijk->njk', active, palette[bones])
    matrices[total == 0] = frame.world
    if not np.isfinite(matrices).all():
        raise ValueError(f'{frame.name} 的蒙皮矩阵无效')
    return matrices


def bind_matrices(model: Model, frame_index: int, mesh_index: int) -> np.ndarray:
    frame = model.frames[frame_index]
    mesh = frame.meshes[mesh_index]
    return skin_matrices(model, frame, mesh.bones, mesh.weights)
