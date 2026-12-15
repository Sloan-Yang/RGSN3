"""A read-only index over the game's PP tables. No member is extracted to disk."""
from dataclasses import dataclass
from pathlib import Path
import re

from .codec import Pack, decode_text

BASE = 'js3_00_02_00.pp'
INDEX = 'js3_00_00_00.pp'
IMAGES = {'.bmp', '.tga', '.jpg', '.jpeg', '.png'}
LIMIT = 256 * 1024 * 1024
SUPPORTED = IMAGES | {'.xx', '.xa'}
SLOTS = {
    101: '内层 1', 102: '内层 2', 103: '内层 3', 104: '内层 4',
    201: '上装', 202: '袖部 / 外层', 203: '下装', 204: '衣饰',
    301: '袜子', 302: '鞋履 A', 303: '鞋履 B', 304: '鞋饰',
    401: '头饰', 402: '眼镜', 403: '耳饰', 404: '饰物 A', 405: '饰物 B',
    501: '配件 1', 502: '配件 2', 503: '配件 3', 504: '配件 4', 505: '配件 5',
}
HAIR = {'hairf.xx': '前发', 'hairb.xx': '后发', 'hairs.xx': '侧发'}
PERSON = ('body.xx', 'head.xx', *HAIR)
# Localized titles keyed by the original numeric IDs, not the order of installed maps.
TITLES = dict(enumerate((
    '樱花街道 家中走廊 更衣间 浴室 客厅 我的房间 卧室 双人房 和室 大宅门厅 '
    '洋室 学校走廊 保健室 楼梯间 教室 神社 海边 白色房间 商业街 站前广场 '
    '月面 空间站 白色舞台 购物中心 地铁站 林间小径 石室 旅馆客厅 圆浴池 车厢 '
    '石像公园 办公室 淋浴间 讲堂 仪式厅 书房 篮球馆 露天温泉 榻榻米房 校门口 '
    '游戏厅 红色房间 瀑布海滩 木屋 街机室 便利店 公寓 热带泳池 火车站 地下月台 '
    '庭院 起居室 琴房 橙色卧室 餐厅 盥洗室 厨房 室内温泉 淋浴房 水渠 '
    '溪流 礼堂 露营地 绿色卧室 紫色卧室 月夜 森林 天空 酒馆 石厅 '
    '金色大厅 花园 挂毯厅 地牢 洞窟 遗迹 游泳池 星空平台'
).split()))
TITLES.update(enumerate('石室卧房 樱花公园 教学楼 玻璃门厅 课室 画室 长廊 木制教室 社殿 钢琴房'.split(), 98))


@dataclass(frozen=True, slots=True)
class Item:
    name: str
    kind: str
    path: str
    member: str = ''
    refined: str = ''
    anchor: str = ''

    def source(self, upgraded=False):
        if upgraded and not self.refined:
            raise ValueError('这个素材没有对应的精修版')
        return Source(self.refined if upgraded else self.path, self.member, self.kind)


@dataclass(frozen=True, slots=True)
class Source:
    path: str
    member: str
    role: str

    @property
    def name(self):
        return self.member or Path(self.path).name

    def read(self):
        file = Path(self.path)
        if self.member:
            return Pack(file).read(self.member)
        if file.stat().st_size > LIMIT:
            raise ValueError(f'{file.name} 超过单个素材的读取上限')
        return file.read_bytes()


def data_folder(root):
    if not root:
        raise ValueError('请先选择游戏目录或其中的 data 文件夹')
    root = Path(root).expanduser().resolve()
    folder = root / 'data' if (root / 'data').is_dir() else root
    if not (folder / INDEX).is_file():
        raise ValueError(f'找不到 {INDEX}，请选择原游戏目录或 data 目录')
    return folder


def slot(name):
    suffix = Path(name).stem.rpartition('_')[2]
    return int(suffix) if len(suffix) == 4 and suffix.isdecimal() else 0


def role(name, archive=''):
    lower = name.lower()
    ext = Path(lower).suffix
    if ext in IMAGES:
        return 'IMAGE'
    if ext == '.xa':
        return 'SHAPES' if lower == 'a01_01.xa' else 'MOTION'
    if lower == 's15_01.xx':
        return 'PLAYER'
    if lower in ('body.xx', 'a15_01.xx'):
        return 'BODY'
    if lower in ('head.xx', 'a01_01.xx'):
        return 'HEAD'
    if lower in HAIR or lower.startswith('a12_'):
        return 'HAIR'
    if lower.startswith('a40_') or slot(lower) in SLOTS:
        return 'CLOTH'
    if lower.startswith('en'):
        return 'LOCATOR'
    if lower.startswith('eo'):
        return 'PROP'
    if archive.lower().startswith(('js3_00_01_', 'js3_01_01_')) or re.match(r'[a-z]{2}\d\d_\d\d_', lower):
        return 'MAP'
    return 'OTHER'


def _member_item(pack, entry, overlay=None):
    name = entry.name
    key = name.lower()
    kind = role(name, pack.path.name)
    label = name
    if kind == 'PLAYER':
        label = '男主  ·  S15'
    elif kind == 'CLOTH' and slot(name) in SLOTS:
        label = f'{SLOTS[slot(name)]}  ·  {name}'
    elif key in HAIR:
        label = f'{HAIR[key]}  ·  {name}'
    elif key in ('sx01_01_01.xa', 'ax01_01_01.xa'):
        label = ('男主' if key.startswith('s') else '住户') + '日常  ·  ' + name
    elif kind == 'SHAPES':
        label = '面部形态  ·  ' + name
    elif kind == 'LOCATOR':
        label = '定位节点  ·  ' + name
    upgrade = str(overlay.path) if overlay and key in overlay.entries else ''
    anchor = key.partition('_')[0] + '_99_99.js3ap' if kind == 'MAP' else ''
    return Item(label, kind, str(pack.path), name, upgrade, anchor if anchor in pack.entries else '')


def _suit(pack):
    return sorted((e for k, e in pack.entries.items()
                   if e.size and k.endswith('.xx') and slot(k) in SLOTS), key=lambda e: slot(e.name))


def _has_wardrobe(pack):
    return {201, 203}.issubset(slot(e.name) for e in _suit(pack))


def _resident(pack, preview=None):
    alt = ''
    if preview and preview.stem.lower() == pack.path.stem.lower() and preview.is_file() and not preview.samefile(pack.path):
        alt = str(preview)
    return Item(pack.path.stem, 'NPC', str(pack.path), refined=alt)


def archive_items(path, refined_dir=None, preview=None):
    pack = Pack(path)
    overlay = None
    if refined_dir:
        alt = refined_dir / path.name
        if alt.is_file() and not alt.samefile(path):
            overlay = Pack(alt)
    items = []
    if {'head.xx', 'body.xx'} <= pack.entries.keys():
        items.append(_resident(pack, preview))
    elif _suit(pack):
        items.append(Item('整套服装  ·  ' + path.stem, 'SUIT', str(path)))
    for key, entry in pack.entries.items():
        if entry.size and Path(key).suffix in SUPPORTED:
            items.append(_member_item(pack, entry, overlay))
    if not items:
        raise ValueError(f'{path.name} 中没有 XX 模型、XA 动作或图像')
    priority = {'NPC': 0, 'SUIT': 0, 'PLAYER': 0, 'LOCATOR': 2, 'MOTION': 3, 'SHAPES': 3, 'IMAGE': 4}
    return sorted(items, key=lambda item: priority.get(item.kind, 1))


def loose_item(path):
    if path.suffix.lower() not in SUPPORTED:
        raise ValueError('请选择 JS3 的 .pp、.xx、.xa 或贴图文件')
    return Item(path.name, role(path.name), str(path))


def _locations(pack, models):
    found = {}
    for raw in pack.read('js00_00_00.lst').splitlines():
        fields = [field.strip() for field in raw.split(b'\t')]
        if len(fields) < 16 or fields[7] == b'0' or not fields[3].isdigit() or not fields[0].isdigit():
            continue
        ident = int(fields[3])
        name, key = (decode_text(fields[i]).lower() for i in (2, 9))
        source = models.get((name, key))
        if not source or ident in found or name == 'dummy.pp':
            continue
        title = f'{ident:02d}   {TITLES.get(ident, "区域")}  ·  {Path(key).stem}'
        found[ident] = Item(title, 'MAP', source.path, source.member, source.refined, decode_text(fields[6]))
    return [found[i] for i in sorted(found)]


def scan(root, refined_dir=None, preview=None):
    """Only read directory tables and the map list, not the models or images."""
    data = data_folder(root)
    result = {k: [] for k in ('people', 'wear', 'locations', 'props', 'models', 'images', 'motions', 'outfits')}
    warnings = []
    models = {}
    overlays = {p.name.lower(): p for p in refined_dir.glob('*.pp')} if refined_dir else {}
    for path in sorted(data.glob('*.pp')):
        name = path.name.lower()
        if name in ('base.pp', 'js3sp01.pp', 'js3sp02.pp', 'js3_99_99_99.pp', 'dummy.pp'):
            continue
        try:
            pack = Pack(path)
        except (OSError, ValueError) as exc:
            warnings.append(f'{name}: {exc}')
            continue
        overlay = None
        if name in overlays:
            try:
                overlay = Pack(overlays[name])
            except (OSError, ValueError) as exc:
                warnings.append(f'精修包 {name}: {exc}')
        for key, entry in pack.entries.items():
            if not entry.size:
                continue
            if key.endswith('.xx'):
                item = _member_item(pack, entry, overlay)
                models[name, key] = item
                result['models'].append(item)
                if item.kind == 'PLAYER':
                    result['people'].append(item)
                elif item.kind == 'PROP':
                    result['props'].append(item)
                elif item.kind == 'CLOTH':
                    result['wear'].append(item)
            elif key.endswith('.xa'):
                result['motions'].append(_member_item(pack, entry))
            elif key.endswith(tuple(IMAGES)):
                result['images'].append(_member_item(pack, entry))
    result['locations'] = _locations(Pack(data / INDEX), models)
    result['motions'].sort(key=lambda x: (x.member.lower() not in ('sx01_01_01.xa', 'ax01_01_01.xa'), x.name))
    for category in ('M_CHA', 'M_COS'):
        for directory in sorted((data / 'SAVE' / category).glob('*'), key=lambda p: p.name.casefold()):
            path = directory / (directory.name + '.pp')
            if not path.is_file():
                continue
            try:
                pack = Pack(path)
            except (OSError, ValueError) as exc:
                warnings.append(f'{path.name}: {exc}')
                continue
            if category == 'M_CHA':
                if {'head.xx', 'body.xx'} <= pack.entries.keys():
                    result['people'].append(_resident(pack, preview))
            elif _suit(pack):
                item = Item(directory.name, 'SUIT', str(path))
                if _has_wardrobe(pack):
                    result['outfits'].append(item)
                result['wear'].append(item)
    result['people'].sort(key=lambda a: (a.kind != 'PLAYER', a.name.lower() != 'sample_004', a.name.casefold()))
    result['wear'].sort(key=lambda a: (a.kind != 'SUIT', a.name.casefold()))
    return result, warnings


def parts(item, upgraded, outfit=''):
    source = item.source(upgraded)
    if item.kind not in ('SUIT', 'NPC'):
        return [source]
    result = []
    if item.kind == 'NPC':
        actor = Pack(Path(source.path))
        for name in PERSON:
            if name in actor.entries:
                result.append(Source(source.path, actor.entries[name].name, role(name)))
        if not outfit:
            raise ValueError('请先选择一套完整服装，或从 PP 中单独打开各模型')
        clothes = Pack(Path(outfit))
        if not _has_wardrobe(clothes):
            raise ValueError('搭配的服装缺少上装或下装')
    else:
        clothes = Pack(Path(source.path))
    result.extend(Source(str(clothes.path), e.name, 'CLOTH') for e in _suit(clothes))
    return result


def garment_tracks(data, names, motion):
    """Resolve secondary XA by authored garment/material ID, not by outfit slot."""
    if not data or not names:
        return
    key = motion.lower()
    match = re.fullmatch(r'a([afpq]\d\d)_\d\d_\d\d\.xa', key)
    if key != 'ax01_01_01.xa' and not match:
        return
    group = b'map' if not match else match[1].encode('ascii')
    index = Pack(data / INDEX)
    names = {s.lower().encode('ascii') for s in names if s.isascii()}
    variants = set()
    for name in index.entries:
        if not (name.startswith('js02_') and name.endswith('.lst')):
            continue
        for row in index.read(name).lower().splitlines():
            fields = row.split(b'\t')
            if names.isdisjoint(fields):
                continue
            variants.update(field for field in fields if re.fullmatch(b'a40_08_p[a-e]', field))
    if not variants:
        return
    rows = [row.split(b'\t') for row in index.read('js00_04_01.lst').lower().splitlines()]
    for row in rows[1:]:
        if row[1:2] != [group]:
            continue
        for variant, filename in zip(rows[0], row):
            if variant not in variants or not re.fullmatch(rb'js3_\d\d_07_\d\d\.pp', filename):
                continue
            file = data / filename.decode('ascii')
            if file.is_file():
                archive = Pack(file)
                xa = (variant + b'_' + group + b'.xa').decode('ascii')
                if xa in archive.entries:
                    yield archive.read(xa)


def face_bank(source, data):
    if source.member:
        pack = Pack(Path(source.path))
        if 'a01_01.xa' in pack.entries:
            return pack.read('a01_01.xa')
    else:
        sibling = Path(source.path).with_name('a01_01.xa')
        if sibling.is_file():
            return loose_item(sibling).source().read()
    if data and (data / BASE).is_file():
        return Pack(data / BASE).read('a01_01.xa')
    return None
