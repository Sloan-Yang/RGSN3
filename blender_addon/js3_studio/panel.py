"""JS3 tools in the 3D Viewport, the File menu and the image editor."""
from functools import wraps
import json
from pathlib import Path

import bpy
from bpy.props import BoolProperty, PointerProperty, StringProperty
from bpy.types import FileHandler, Operator, Panel
from bpy_extras.io_utils import ExportHelper, ImportHelper, poll_file_object_drop

from . import catalog, delivery, library, materials, rig, scene, view


def _guard(fn):
    def run(self, context, *args):
        try:
            return fn(self, context, *args)
        except (ValueError, OSError, RuntimeError) as error:
            self.report({'ERROR'}, str(error))
            return {'CANCELLED'}

    # Blender checks co_argcount when it registers an operator.
    if fn.__name__ == 'invoke':
        @wraps(fn)
        def invoke(self, context, event):
            return run(self, context, event)
        return invoke

    @wraps(fn)
    def execute(self, context):
        return run(self, context)
    return execute


def _refresh(context, operator):
    warnings = library.scan(context)
    if warnings:
        print('JS3 Studio:', *warnings, sep='\n')
        operator.report({'WARNING'}, f'跳过 {len(warnings)} 个无法读取的包：{warnings[0]}')


def _image(context, source):
    image = materials.load_image(source.read(), source.name)
    image.use_fake_user = True
    if not bpy.app.background:
        area = next((a for a in context.screen.areas if a.type == 'IMAGE_EDITOR'), None)
        if not area:
            area = next(iter(view.areas(context)), None)
        if area:
            area.type = 'IMAGE_EDITOR'
            area.spaces.active.image = image
            area.spaces.active.show_region_ui = True
    return image


def _preview_clips(context, source):
    scene.armature(scene.current(context))
    clips = rig.clips(source.read())
    if not clips:
        raise ValueError('此 XA 没有可用的骨骼动作')
    state = context.window_manager.js3
    state.bank_path = source.path
    state.bank_member = source.member
    state.clip_index = 0
    state.clips.clear()
    for slot, name in clips:
        clip = state.clips.add()
        clip.name, clip.slot = name, slot
    if not bpy.app.background:
        bpy.ops.js3.apply_clip('INVOKE_DEFAULT')


def _animate(context, source, slot, name):
    root = scene.current(context)
    arm = scene.armature(root)
    if context.mode not in ('OBJECT', 'POSE'):
        raise ValueError('请在物体模式或姿态模式加载动作')
    tracks = catalog.garment_tracks(library.data_dir(context), json.loads(root['js3_garments']), source.name)
    end = rig.animate(context, arm, source.read(), slot, name, garments=tracks)
    return f'{name}  ·  1–{end} 帧'


def _open(context, operator, item, upgraded):
    if not item:
        raise ValueError('请先选择素材')
    state = context.window_manager.js3
    if item.kind == 'MOTION':
        _preview_clips(context, item.source())
        return {'FINISHED'}
    if item.kind == 'IMAGE':
        image = _image(context, item.source())
        info = f'已打包 {image.name}  ·  {image.size[0]} × {image.size[1]}'
    elif item.kind == 'SHAPES':
        count = scene.apply_shapes(scene.current(context), item.source().read())
        info = f'已添加 {count} 个形态键'
    else:
        outfit = ''
        if item.kind == 'NPC':
            choice = state.outfits.get(state.outfit)
            if not choice:
                raise ValueError('请先读取素材库，并选择一套完整的搭配')
            outfit = choice.path
        root = scene.import_model(context, item, upgraded, outfit, library.data_dir(context),
                                  separate=state.separate, expressions=state.expressions)
        view.focus(context, root, state.material)
        if root.get('js3_nodes_only'):
            info = f'{root.name}  ·  仅含定位节点，无三角面'
        else:
            info = f'{root.name}  ·  {sum(o.type == "MESH" for o in root.all_objects)} 个网格'
    operator.report({'INFO'}, info)
    return {'FINISHED'}


class JS3_OT_scan(Operator):
    """读取原游戏 PP 目录和地图表，不解包、不修改游戏文件"""
    bl_idname = 'js3.scan'
    bl_label = '读取原版素材库'

    @_guard
    def execute(self, context):
        _refresh(context, self)
        state = context.window_manager.js3
        self.report({'INFO'}, f'人物 {len(state.people)}   服装 {len(state.wear)}   地图 {len(state.locations)}   道具 {len(state.props)}')
        return {'FINISHED'}


class JS3_OT_load(Operator):
    """直接读取选中的素材，原文件保持不变"""
    bl_idname = 'js3.load'
    bl_label = '打开 JS3 素材'
    bl_options = {'UNDO'}
    upgraded: BoolProperty(name='使用精修版', options={'SKIP_SAVE'})

    @_guard
    def execute(self, context):
        return _open(context, self, context.window_manager.js3.selected(), self.upgraded)


class JS3_OT_library(Operator):
    """选择原版角色、套装、地图、道具、动作和贴图"""
    bl_idname = 'js3.library'
    bl_label = 'JS3 素材库'
    bl_options = {'UNDO'}
    archive: BoolProperty(options={'HIDDEN', 'SKIP_SAVE'})
    upgraded: BoolProperty(name='使用精修版', options={'SKIP_SAVE'})

    @_guard
    def invoke(self, context, event):
        state = context.window_manager.js3
        if not self.archive and not state.loaded and library.data_dir(context):
            _refresh(context, self)
        return context.window_manager.invoke_props_dialog(self, width=460, confirm_text='打开素材')

    def draw(self, context):
        state = context.window_manager.js3
        if not state.loaded and state.group != 'archive':
            self.layout.prop(library.prefs(context), 'game_dir', text='游戏目录')
            self.layout.operator('js3.scan', icon='FILE_FOLDER')
            return
        item = library.draw_list(self.layout, state, dialog=True)
        if item and item.refined:
            self.layout.prop(self, 'upgraded')

    @_guard
    def execute(self, context):
        item = context.window_manager.js3.selected()
        return _open(context, self, item, bool(item and item.refined and self.upgraded))


class JS3_OT_file(Operator, ImportHelper):
    """打开游戏原包、独立模型、动作库或贴图；也可把 PP / XX / XA 拖入 3D 视图"""
    bl_idname = 'import_scene.js3'
    bl_label = '打开 JS3 文件'
    bl_options = {'UNDO'}
    filter_glob: StringProperty(default='*.pp;*.xx;*.xa;*.bmp;*.tga;*.jpg;*.jpeg;*.png', options={'HIDDEN'})

    def invoke(self, context, event):
        if self.properties.is_property_set('filepath') and self.filepath:
            return self.execute(context)
        data = library.data_dir(context)
        if data:
            self.filepath = str(data) + '/'
        return ImportHelper.invoke(self, context, event)

    @_guard
    def execute(self, context):
        path = library.path_for(self.filepath)
        if not path or not path.is_file():
            raise ValueError('请选择一个游戏素材文件')
        if path.suffix.lower() != '.pp':
            return _open(context, self, catalog.loose_item(path), False)
        state = context.window_manager.js3
        _, refined, preview = library.folders(context)
        items = catalog.archive_items(path, refined, preview)
        if items[0].kind == 'NPC' and not state.outfits and library.data_dir(context):
            _refresh(context, self)
        state.set_items('archive', items)
        state.group = 'archive'
        if not bpy.app.background:
            bpy.ops.js3.library('INVOKE_DEFAULT', archive=True)
        return {'FINISHED'}


class JS3_FH_assets(FileHandler):
    bl_idname = 'JS3_FH_assets'
    bl_label = 'JS3 游戏素材'
    bl_import_operator = 'import_scene.js3'
    bl_file_extensions = '.pp;.xx;.xa'

    @classmethod
    def poll_drop(cls, context):
        return poll_file_object_drop(context)


class JS3_OT_clip(Operator):
    """把选定的动作片段转换为当前 JS3 骨架的 Blender 动作"""
    bl_idname = 'js3.apply_clip'
    bl_label = '应用 XA 动作'
    bl_options = {'UNDO'}

    def invoke(self, context, event):
        return context.window_manager.invoke_props_dialog(self, width=400, confirm_text='应用到骨架')

    def draw(self, context):
        library.clips_ui(self.layout, context.window_manager.js3, 10)

    @_guard
    def execute(self, context):
        state = context.window_manager.js3
        if state.clip_index >= len(state.clips):
            raise ValueError('请先选择一个动作片段')
        clip = state.clips[state.clip_index]
        source = catalog.Source(state.bank_path, state.bank_member, 'MOTION')
        name = f'{Path(source.name).stem} · {clip.slot:03d}  {clip.name}'
        self.report({'INFO'}, _animate(context, source, clip.slot, name))
        return {'FINISHED'}


class JS3_OT_walk(Operator):
    """从原版 SX / AX 日常动作库加载行走片段，按空格播放"""
    bl_idname = 'js3.walk'
    bl_label = '加载行走'
    bl_options = {'UNDO'}

    @_guard
    def execute(self, context):
        root = scene.current(context)
        scene.armature(root)
        state = context.window_manager.js3
        if not state.motions:
            _refresh(context, self)
        kind = json.loads(root['js3_plan'])['kind']
        key = 'sx01_01_01.xa' if kind == 'PLAYER' else 'ax01_01_01.xa'
        source = next((r.item().source() for r in state.motions if r.member.lower() == key), None)
        if not source:
            raise ValueError(f'原版动作库中缺少 {key}')
        self.report({'INFO'}, _animate(context, source, 2, '行走  ·  ' + key))
        return {'FINISHED'}


class JS3_OT_focus(Operator):
    """回到这个模型或地图的初始观察位置"""
    bl_idname = 'js3.focus'
    bl_label = '定位'

    @_guard
    def execute(self, context):
        root = scene.current(context)
        if not root:
            raise ValueError('请先选择一个 JS3 素材')
        view.focus(context, root, context.window_manager.js3.material)
        return {'FINISHED'}


class JS3_OT_rig(Operator):
    """选中并显示骨架；再次点击则隐藏骨架叠加层并选中主网格"""
    bl_idname = 'js3.toggle_rig'
    bl_label = '骨架'
    bl_options = {'UNDO'}

    @_guard
    def execute(self, context):
        root = scene.current(context)
        arm = scene.armature(root)
        if context.mode != 'OBJECT':
            raise ValueError('请先回到物体模式')
        show = context.active_object != arm
        if show:
            for obj in context.selected_objects:
                obj.select_set(False)
            arm.hide_set(False)
            arm.select_set(True)
            context.view_layer.objects.active = arm
        else:
            scene.activate(context, root)
        for area in view.areas(context):
            area.spaces.active.overlay.show_bones = show
        return {'FINISHED'}


class JS3_OT_compare(Operator):
    """在同一视角切换两个独立集合，原有编辑保留在各自的版本中"""
    bl_idname = 'js3.compare'
    bl_label = '切换对照版本'
    bl_options = {'UNDO'}

    @_guard
    def execute(self, context):
        root = scene.current(context)
        if not root or not json.loads(root['js3_plan'])['refined']:
            raise ValueError('当前素材没有精修对照包')
        other = scene.switch(context, root, library.data_dir(context))
        self.report({'INFO'}, other.name)
        return {'FINISHED'}


class JS3_OT_export(Operator, ExportHelper):
    """从原 XX 结构重建所选网格所在的模型；游戏包合并同包文件。不覆盖任何现有文件"""
    bl_idname = 'export_scene.js3'
    bl_label = '另存 JS3 副本'
    pack: BoolProperty(name='导出为 PP', options={'HIDDEN', 'SKIP_SAVE'})
    filter_glob: StringProperty(default='*.xx', options={'HIDDEN', 'SKIP_SAVE'})
    check_existing: BoolProperty(default=False, options={'HIDDEN'})

    @property
    def filename_ext(self):
        return '.pp' if self.pack else '.xx'

    @_guard
    def invoke(self, context, event):
        name = delivery.suggested_name(context, self.pack)
        self.filter_glob = '*' + self.filename_ext
        work = Path(bpy.data.filepath).parent if bpy.data.filepath else Path.home() / 'Documents'
        self.filepath = str(work / name)
        return ExportHelper.invoke(self, context, event)

    def draw(self, context):
        self.layout.label(text='只另存新文件，不覆盖原包', icon='LOCKED')
        self.layout.label(text='写入基础网格、UV、权重和原贴图像素')
        self.layout.label(text='不烘焙动作、形态键或着色节点')

    @_guard
    def execute(self, context):
        _, refined, preview = library.folders(context)
        protected = [library.data_dir(context), refined]
        if preview:
            protected.append(preview.parent)
        target = delivery.save(context, bpy.path.abspath(self.filepath), self.pack, protected, refined)
        self.report({'INFO'}, f'副本已保存：{target}')
        return {'FINISHED'}


class JS3_OT_return(Operator):
    bl_idname = 'js3.return_to_view'
    bl_label = '返回 3D 视图'

    def execute(self, context):
        context.area.type = 'VIEW_3D'
        return {'FINISHED'}


class JS3_PT_image(Panel):
    bl_label = 'JS3 贴图'
    bl_space_type = 'IMAGE_EDITOR'
    bl_region_type = 'UI'
    bl_category = 'JS3'

    def draw(self, context):
        self.layout.operator('js3.return_to_view', icon='VIEW3D')


class JS3_PT_library(Panel):
    bl_label = 'JS3  ·  游戏素材库'
    bl_space_type = 'VIEW_3D'
    bl_region_type = 'UI'
    bl_category = 'JS3'

    def draw(self, context):
        state = context.window_manager.js3
        layout = self.layout
        if not state.loaded:
            layout.prop(library.prefs(context), 'game_dir', text='')
            row = layout.row()
            row.scale_y = 1.3
            row.operator('js3.scan', icon='ASSET_MANAGER')
            layout.operator('import_scene.js3', text='打开 PP / XX / XA', icon='FILE_FOLDER')
            if not state.archive:
                return
        else:
            row = layout.row(align=True)
            row.operator('import_scene.js3', text='打开文件', icon='FILE_FOLDER')
            row.operator('js3.library', text='展开', icon='WINDOW')
            row.operator('js3.scan', text='', icon='FILE_REFRESH')
        item = library.draw_list(layout, state)
        if not item:
            return
        row = layout.row(align=True)
        row.scale_y = 1.28
        verb = {'MOTION': '选择动作片段', 'IMAGE': '打开贴图', 'SHAPES': '加载面部形态键'}.get(item.kind, '打开原版')
        row.operator('js3.load', text=verb, icon='IMPORT').upgraded = False
        if item.refined:
            row.operator('js3.load', text='精修版', icon='MOD_SUBSURF').upgraded = True
        if item.kind == 'MOTION' and state.clips and state.bank_path == item.path and state.bank_member == item.member:
            library.clips_ui(layout, state, 3)
            layout.operator_context = 'EXEC_DEFAULT'
            layout.operator('js3.apply_clip', icon='ACTION')


class JS3_PT_asset(Panel):
    bl_label = '当前素材'
    bl_space_type = 'VIEW_3D'
    bl_region_type = 'UI'
    bl_category = 'JS3'

    @classmethod
    def poll(cls, context):
        return scene.current(context) is not None

    def draw(self, context):
        layout = self.layout
        root = scene.current(context)
        plan = json.loads(root['js3_plan'])
        layout.label(text=root.name, icon='OUTLINER_COLLECTION', translate=False)
        row = layout.row(align=True)
        row.operator('js3.focus', icon='ZOOM_SELECTED')
        if plan['refined']:
            row.operator('js3.compare', text='切回原版' if root['js3_upgraded'] else '对照精修版', icon='UV_SYNC_SELECT')
        if any(obj.type == 'ARMATURE' for obj in root.objects):
            row = layout.row(align=True)
            row.operator('js3.toggle_rig', icon='ARMATURE_DATA')
            if plan['kind'] in ('PLAYER', 'NPC', 'SUIT'):
                row.operator('js3.walk', icon='ACTION')
        obj = context.active_object
        if obj and 'js3_source' in obj:
            layout.label(text=obj['js3_source'], icon='MESH_DATA', translate=False)
            row = layout.row(align=True)
            row.enabled = context.mode == 'OBJECT'
            row.operator('export_scene.js3', text='另存 XX', icon='EXPORT').pack = False
            row.operator('export_scene.js3', text='另存 PP', icon='PACKAGE').pack = True


class JS3_PT_paths(Panel):
    bl_label = '素材路径'
    bl_space_type = 'VIEW_3D'
    bl_region_type = 'UI'
    bl_category = 'JS3'
    bl_options = {'DEFAULT_CLOSED'}

    def draw(self, context):
        layout = self.layout
        pref = library.prefs(context)
        for prop in ('game_dir', 'refined_dir', 'preview'):
            layout.prop(pref, prop)
        layout.operator('js3.scan', text='重新读取', icon='FILE_REFRESH')


def _import_menu(self, context):
    self.layout.operator('js3.library', text='JS3 游戏素材库')
    self.layout.operator('import_scene.js3', text='JS3 游戏文件 (.pp / .xx / .xa)')


def _export_menu(self, context):
    self.layout.operator('export_scene.js3', text='JS3 模型副本 (.xx)').pack = False
    self.layout.operator('export_scene.js3', text='JS3 资源包副本 (.pp)').pack = True


_CLASSES = (*library.CLASSES, JS3_OT_scan, JS3_OT_load, JS3_OT_library, JS3_OT_file, JS3_FH_assets,
            JS3_OT_clip, JS3_OT_walk, JS3_OT_focus, JS3_OT_rig, JS3_OT_compare, JS3_OT_export,
            JS3_OT_return, JS3_PT_image, JS3_PT_library, JS3_PT_asset, JS3_PT_paths)


def register():
    for cls in _CLASSES:
        bpy.utils.register_class(cls)
    bpy.types.WindowManager.js3 = PointerProperty(type=library.JS3_Browser, options={'SKIP_SAVE'})
    bpy.types.TOPBAR_MT_file_import.append(_import_menu)
    bpy.types.TOPBAR_MT_file_export.append(_export_menu)


def unregister():
    bpy.types.TOPBAR_MT_file_export.remove(_export_menu)
    bpy.types.TOPBAR_MT_file_import.remove(_import_menu)
    del bpy.types.WindowManager.js3
    for cls in reversed(_CLASSES):
        bpy.utils.unregister_class(cls)
