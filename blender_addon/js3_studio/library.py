"""Window-local JS3 asset browser. Loading a .blend never reads a game directory."""
from pathlib import Path

import bpy
from bpy.props import BoolProperty, CollectionProperty, EnumProperty, IntProperty, StringProperty
from bpy.types import AddonPreferences, PropertyGroup, UIList

from . import catalog

GROUPS = (('people', '人物', '组装角色、头部、头发和服装', 'ARMATURE_DATA', 0),
          ('wear', '服装', '保存的整套搭配及原始服装部件', 'MOD_CLOTH', 1),
          ('locations', '地图', '按游戏中的场景编号排列', 'WORLD_DATA', 2),
          ('props', '道具', '家具、物件、场景配件', 'OBJECT_DATA', 3),
          ('models', '全部 XX', '游戏主资源包中的独立模型', 'MESH_DATA', 4),
          ('images', '贴图', '独立贴图；模型的内嵌贴图会随模型导入', 'IMAGE_DATA', 5),
          ('motions', '动作 XA', '选择骨架后打开动作库', 'ACTION', 6),
          ('archive', '已打开的 PP', '从文件菜单或拖放打开的包', 'FILE_ARCHIVE', 7))
ICONS = {'PLAYER': 'ARMATURE_DATA', 'NPC': 'USER', 'MAP': 'WORLD_DATA', 'PROP': 'OBJECT_DATA',
         'IMAGE': 'IMAGE_DATA', 'MOTION': 'ACTION', 'SHAPES': 'SHAPEKEY_DATA', 'BODY': 'ARMATURE_DATA',
         'CLOTH': 'MOD_CLOTH', 'SUIT': 'MOD_CLOTH', 'HEAD': 'MESH_MONKEY', 'HAIR': 'CURVES_DATA',
         'LOCATOR': 'EMPTY_AXIS'}


class JS3_Preferences(AddonPreferences):
    bl_idname = __package__
    game_dir: StringProperty(name='原版游戏', description='选择 rgsn3 或其 data 文件夹', subtype='DIR_PATH')
    refined_dir: StringProperty(name='精修目录', description='可选，放有精修 PP 的 refined 文件夹', subtype='DIR_PATH')
    preview: StringProperty(name='角色对照包', description='可选，与原版角色存档同名的精修 PP', subtype='FILE_PATH')

    def draw(self, context):
        layout = self.layout
        layout.use_property_split = True
        for key in ('game_dir', 'refined_dir', 'preview'):
            layout.prop(self, key)
        layout.label(text='3D 视图按 N → JS3，或选择「文件 → 导入 → JS3」。原文件只读。', icon='INFO')


def prefs(context):
    return context.preferences.addons[__package__].preferences


def path_for(value):
    if value:
        return Path(bpy.path.abspath(value)).resolve()
    return None


def folders(context):
    pref = prefs(context)
    return path_for(pref.game_dir), path_for(pref.refined_dir), path_for(pref.preview)


def data_dir(context):
    root = path_for(prefs(context).game_dir)
    if not root:
        return None
    return next((p for p in (root, root / 'data') if (p / catalog.INDEX).is_file()), None)


class JS3_Row(PropertyGroup):
    name: StringProperty()
    path: StringProperty()
    member: StringProperty()
    kind: StringProperty()
    refined: StringProperty()
    anchor: StringProperty()

    def item(self):
        return catalog.Item(self.name, self.kind, self.path, self.member, self.refined, self.anchor)

    def matches(self, text):
        return not text or text in self.name.lower() or text in self.member.lower() or text in Path(self.path).name.lower()


class JS3_Clip(PropertyGroup):
    name: StringProperty()
    slot: IntProperty()


def _filter(state, _context):
    text = state.query.strip().lower()
    state.index = next((i for i, row in enumerate(getattr(state, state.group)) if row.matches(text)), 0)


def _group(state, context):
    state.query = ''
    state.index = 0


class JS3_Browser(PropertyGroup):
    group: EnumProperty(name='分类', items=GROUPS, update=_group)
    query: StringProperty(name='搜索', description='名称、文件名或所在包名', update=_filter, options={'TEXTEDIT_UPDATE'})
    index: IntProperty(default=0, min=0)
    outfit: StringProperty(name='搭配', default='COS2')
    people: CollectionProperty(type=JS3_Row)
    wear: CollectionProperty(type=JS3_Row)
    locations: CollectionProperty(type=JS3_Row)
    props: CollectionProperty(type=JS3_Row)
    models: CollectionProperty(type=JS3_Row)
    images: CollectionProperty(type=JS3_Row)
    motions: CollectionProperty(type=JS3_Row)
    archive: CollectionProperty(type=JS3_Row)
    outfits: CollectionProperty(type=JS3_Row)
    clips: CollectionProperty(type=JS3_Clip)
    clip_index: IntProperty(default=0, min=0)
    bank_path: StringProperty()
    bank_member: StringProperty()
    loaded: StringProperty()
    separate: BoolProperty(name='新场景', description='新建 Blender 场景，保留当前项目；关闭则加入当前场景', default=True)
    material: BoolProperty(name='材质预览', description='显示贴图和透明材质；关闭则使用快速实体预览', default=True)
    expressions: BoolProperty(name='自动导入表情', description='将匹配的 XA 面部数据转换成形态键', default=True)

    def selected(self):
        rows = getattr(self, self.group)
        if self.index < len(rows) and rows[self.index].matches(self.query.strip().lower()):
            return rows[self.index].item()
        return None

    def set_items(self, group, items):
        rows = getattr(self, group)
        rows.clear()
        for item in items:
            row = rows.add()
            row.name, row.kind, row.path = item.name, item.kind, item.path
            row.member, row.refined, row.anchor = item.member, item.refined, item.anchor


class JS3_UL_assets(UIList):
    def draw_item(self, context, layout, data, item, icon, active_data, active_propname, index):
        row = layout.row(align=True)
        row.label(text=item.name, icon=ICONS.get(item.kind, 'MESH_DATA'), translate=False)
        if item.refined:
            row.label(text='', icon='MOD_SUBSURF')

    def filter_items(self, context, data, propname):
        text = data.query.strip().lower()
        flags = [self.bitflag_filter_item if item.matches(text) else 0 for item in getattr(data, propname)] if text else []
        return flags, []


class JS3_UL_clips(UIList):
    def draw_item(self, context, layout, data, item, icon, active_data, active_propname, index):
        layout.label(text=f'{item.slot:03d}   {item.name}', icon='ACTION', translate=False)


def scan(context):
    root, overlay, preview = folders(context)
    if not root:
        raise ValueError('请先指定原版游戏目录，或直接打开 PP / XX 文件')
    groups, warnings = catalog.scan(root, overlay, preview)
    state = context.window_manager.js3
    for key, items in groups.items():
        state.set_items(key, items)
    state.loaded = str(root)
    if state.outfit not in state.outfits and state.outfits:
        state.outfit = state.outfits[0].name
    state.group = 'people'
    return warnings


def draw_list(layout, state, *, dialog=False):
    layout.prop(state, 'group', text='')
    rows = getattr(state, state.group)
    row = layout.row(align=True)
    row.prop(state, 'query', text='', icon='VIEWZOOM', placeholder='搜索名称或文件')
    row.label(text=str(len(rows)))
    if not rows:
        layout.label(text='请先打开 PP 文件' if state.group == 'archive' else '该分类为空', icon='INFO')
        return None
    layout.template_list('JS3_UL_assets', state.group, state, state.group, state, 'index',
                         rows=9 if dialog else 5, maxrows=10 if dialog else 6, sort_lock=True)
    item = state.selected()
    if not item:
        layout.label(text='没有匹配项', icon='INFO')
        return None
    hint = Path(item.path).name
    if dialog and item.member:
        hint += '  /  ' + item.member
    layout.label(text=hint, icon='FILE_ARCHIVE', translate=False)
    if item.kind == 'NPC':
        layout.prop_search(state, 'outfit', state, 'outfits', text='搭配')
        if not state.outfits:
            layout.label(text='组装人物需先读取游戏目录', icon='INFO')
    if item.kind not in {'MOTION', 'IMAGE', 'SHAPES'}:
        row = layout.row(align=True)
        row.prop(state, 'separate')
        row.prop(state, 'material')
        if item.kind in ('HEAD', 'NPC'):
            layout.prop(state, 'expressions')
    return item


def clips_ui(layout, state, rows):
    label = state.bank_member or Path(state.bank_path).name
    layout.label(text=label, icon='ACTION', translate=False)
    layout.template_list('JS3_UL_clips', 'motions', state, 'clips', state, 'clip_index', rows=rows, maxrows=12)


CLASSES = (JS3_Preferences, JS3_Row, JS3_Clip, JS3_Browser, JS3_UL_assets, JS3_UL_clips)
