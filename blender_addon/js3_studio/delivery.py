"""Rebuild from the original XX, not from the displayed pose. Do not modify inputs."""
from hashlib import sha256
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory

from . import catalog, codec, export, rig, scene


def selection(context):
    root = scene.current(context)
    obj = context.active_object
    if not root or not obj or obj.type != 'MESH' or obj.get('js3_asset') != root['js3_id']:
        raise ValueError('请在物体模式下选中一个导入的 JS3 网格')
    if context.mode != 'OBJECT':
        raise ValueError('请先退出编辑模式，再导出模型')
    return root, json.loads(root['js3_sources']), obj['js3_part']


def suggested_name(context, pack):
    _, sources, index = selection(context)
    info = sources[index]
    path = Path(info['path'])
    if not pack:
        return Path(info['member'] or path.name).name
    if info['member']:
        return path.name
    if path.parent.name.lower().startswith('js3_'):
        return path.parent.name + '.pp'
    return path.stem + '.pp'


def _build(root, i, meta):
    source = catalog.Source(meta['path'], meta['member'], meta['role'])
    content = source.read()
    if sha256(content).hexdigest() != meta['digest']:
        raise ValueError(f'{source.name} 已被替换，无法按旧顶点编号回写。请重新导入')
    objects = [o for o in root.all_objects if o.type == 'MESH' and o.get('js3_part') == i]
    for obj in objects:
        if any(mod.type != 'ARMATURE' and mod.show_viewport for mod in obj.modifiers):
            raise ValueError(f'{obj.name} 有未应用的几何修改器。请先在副本上应用修改器')
    if len({(o['js3_frame'], o['js3_mesh']) for o in objects}) != len(objects):
        raise ValueError('同一子网格有多个副本，请把副本移出该 JS3 集合后再导出')
    if not objects:
        return content
    model = codec.parse(content)
    pose = root.get(f'js3_rest_{i}')
    if pose:
        rig.apply_rest(model, json.loads(pose))
    result = export.rebuild(model, objects)
    codec.parse(result)
    return result


def _package(context, root, sources, index, refined):
    info = sources[index]
    original = Path(info['path'])
    name = suggested_name(context, True)
    files = {}
    # Game overlays contain display models only. Preserve unrelated existing
    # refinements when editing one map out of a multi-map archive.
    base = None
    if info['member'] and not original.name.lower().startswith('js3_') and original.name.lower() != 'room.pp':
        base = original  # saved resident / wardrobe, including animation banks
    elif refined and (refined / name).is_file():
        base = refined / name
    targets = {i: s for i, s in enumerate(sources) if s['path'] == info['path']}
    keys = {(s['member'] or original.name).lower() for s in targets.values()}
    if base:
        pack = codec.Pack(base)
        for key, entry in pack.entries.items():
            if key not in keys:
                files[entry.name] = pack.read(key)
    for i, src in targets.items():
        files[src['member'] or original.name] = _build(root, i, src)
    return files


def save(context, destination, pack, protected, refined):
    root, sources, index = selection(context)
    dest = Path(destination).resolve()
    if dest.suffix.lower() != ('.pp' if pack else '.xx'):
        raise ValueError('导出文件扩展名不正确')
    if dest.exists():
        raise ValueError('不覆盖已有文件，请另选文件名或空文件夹')
    if any(directory and dest.is_relative_to(directory.resolve()) for directory in protected):
        raise ValueError('原版和精修素材目录为只读，请另存到工作目录')
    dest.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix='.js3-', dir=dest.parent) as folder:
        tmp = Path(folder) / dest.name
        if pack:
            files = _package(context, root, sources, index, refined)
            codec.write_pack(tmp, files)
            test = codec.Pack(tmp)
            if len(test.entries) != len(files) or any(test.read(key) != value for key, value in files.items()):
                raise ValueError('导出包回读不一致，未写入目标目录')
        else:
            tmp.write_bytes(_build(root, index, sources[index]))
        # Both operations refuse a racing writer; os.replace would clobber it.
        if os.name == 'nt':
            tmp.rename(dest)
        else:
            os.link(tmp, dest)
    return dest
