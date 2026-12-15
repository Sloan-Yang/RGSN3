"""Packed JS3 textures and editable Blender shaders for a single XX model."""

from hashlib import blake2s
from struct import unpack_from

import bpy


_LIGHTMAP = 'rfx_irradiance.png'


def _jpeg_size(data):
    # APP, comment and table segments can precede the frame header.
    pos = 2
    while pos + 4 <= len(data) and data[pos] == 255:
        pos += 1
        marker = data[pos]
        if marker == 255:
            continue
        if marker in (0xD9, 0xDA):
            break
        size = unpack_from('>H', data, pos + 1)[0]
        if size < 2 or pos + size >= len(data):
            break
        if 0xC0 <= marker <= 0xCF and marker not in (0xC4, 0xC8, 0xCC) and size >= 8:
            height, width = unpack_from('>HH', data, pos + 4)
            return width, height
        pos += size + 1
    raise ValueError('JPEG 缺少有效的图像帧')


def _identify(data):
    # Trust the embedded file header, not the XX kind, extension or dimensions.
    # Refined packs can store JPEGs under BMP names and PNGs under TGA names.
    if not 18 <= len(data) <= 256 << 20:
        raise ValueError('贴图数据长度异常')
    if data[:8] == b'\x89PNG\r\n\x1a\n' and len(data) >= 33 and data[12:16] == b'IHDR':
        return 'png', unpack_from('>II', data, 16)
    if data[:2] == b'\xff\xd8':
        return 'jpg', _jpeg_size(data)
    if data[:2] in (b'BM', b'MB', b'\0\0'):
        dib = unpack_from('<I', data, 14)[0]
        if dib == 12 and len(data) >= 26 and data[22:24] == b'\1\0':
            return 'bmp', unpack_from('<HH', data, 18)
        if dib in (40, 52, 56, 108, 124) and len(data) >= 14 + dib and data[26:28] == b'\1\0':
            width, height = unpack_from('<ii', data, 18)
            return 'bmp', (width, abs(height))
    if data[1] <= 1 and data[2] in (1, 2, 3, 9, 10, 11) and data[16] in (8, 15, 16, 24, 32):
        return 'tga', unpack_from('<HH', data, 12)
    raise ValueError('无法识别贴图格式，需要 BMP、TGA、PNG 或 JPEG')


def load_image(raw: bytes, name: str) -> bpy.types.Image:
    """Pack a file directly from an archive slice. No archive name becomes a path."""
    ext, size = _identify(raw)
    if not all(0 < n <= 8192 for n in size):
        raise ValueError(f'贴图尺寸超出限制：{name}（{size[0]} × {size[1]}）')
    if ext == 'bmp' and raw[:2] != b'BM':
        raw = b'BM' + memoryview(raw)[2:]
    digest = blake2s(raw, digest_size=12).hexdigest()
    image = bpy.data.images.new(name.replace('\\', '/').split('/')[-1], width=1, height=1)
    valid = False
    try:
        image.source = 'FILE'
        image.filepath_raw = f'//textures/js3_{digest}.{ext}'
        image.pack(data=bytes(raw), data_len=len(raw))
        if image.packed_file is None or image.size[:] != size:
            raise ValueError(f'无法解码贴图：{name}')
        image['js3_texture'] = name.lower()
        valid = True
        return image
    finally:
        if not valid:
            bpy.data.images.remove(image)


def _linear(x):
    return x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4


def _tint(source, role, finish):
    rgb = source.diffuse[:3]
    if role in ('SCENE', 'MAP', 'PROP', 'OTHER'):
        rgb = [max(d, a * 0.86) * 1.19 for d, a in zip(rgb, source.ambient)]
    elif role == 'CLOTH' or 'huku' in source.name.lower():
        rgb = [d * 1.16 for d in rgb]
    if finish in (8, 18):
        rgb = [max(d, floor) for d, floor in zip(rgb, (0.67, 0.72, 0.72))]
    return tuple(_linear(min(float(v), 1.0)) for v in rgb) + (1.0,)


# Roughness, metallic. RFX1's finish byte is not meaningful on stock meshes.
_FINISH = {
    2: (0.36, 0), 3: (0.85, 0), 4: (0.78, 0), 5: (0.48, 0), 6: (0.28, 0.72),
    7: (0.12, 0), 8: (0.72, 0), 9: (0.16, 0), 12: (0.24, 0), 15: (0.25, 0),
    18: (0.7, 0), 19: (0.42, 0),
}


class Materials:
    def __init__(self, model, role):
        self.model = model
        self.role = role
        self._materials = {}
        self._images = {}

    def _image(self, name):
        key = name.lower()
        if key not in self._images:
            texture = self.model.textures.get(key)
            if texture is None:
                return None
            image = load_image(texture.data, texture.name)
            if key == _LIGHTMAP:
                image.colorspace_settings.name = 'Non-Color'
            self._images[key] = image
        return self._images[key]

    def get(self, mesh) -> bpy.types.Material:
        flags = mesh.flags
        finish = flags[11] if flags[12:] == b'RFX1' else 0
        extra = len(mesh.extra)
        baked = bool(finish and flags[10] == 1 and extra == 1)
        key = (mesh.material, flags[0] & 12, finish, extra, baked)
        if key not in self._materials:
            self._materials[key] = self._build(*key)
        return self._materials[key]

    def _build(self, index, mode, finish, extra, baked):
        if not 0 <= index < len(self.model.materials):
            return bpy.data.materials.new('JS3 · 未指定材质')
        source = self.model.materials[index]
        material = bpy.data.materials.new(source.name or f'JS3 · 材质 {index}')
        material['js3_material'] = index
        tree = material.node_tree
        tree.nodes.clear()
        link = tree.links.new

        def node(kind, x, y, label):
            n = tree.nodes.new('ShaderNode' + kind)
            n.location = x, y
            n.label = label
            n.select = False
            return n

        def texture(name, layer, x, y, label):
            uv = node('UVMap', x - 220, y, layer)
            uv.uv_map = layer
            tex = node('TexImage', x, y, label)
            tex.image = self._image(name)
            if tex.image is None:
                tex.label = '缺少贴图 · ' + name
            link(uv.outputs[0], tex.inputs['Vector'])
            return tex

        def multiply(color, factor, x, y, label):
            mix = node('MixRGB', x, y, label)
            mix.blend_type = 'MULTIPLY'
            mix.inputs[0].default_value = 1
            link(color, mix.inputs[1])
            if isinstance(factor, tuple):
                mix.inputs[2].default_value = factor
            else:
                link(factor, mix.inputs[2])
            return mix.outputs[0]

        tint = _tint(source, self.role, finish)
        opacity = min(float(source.diffuse[3]), 1.0)
        material.diffuse_color = (*tint[:3], opacity)
        main, *others = source.textures
        x = -580 - 230 * (min(tint) < 1) - 220 * baked
        albedo = texture(main, 'Albedo', x, 300, '原色 · XX 1') if main else None
        color = alpha = None
        if albedo and albedo.image:
            color = albedo.outputs['Color']
            if albedo.image.depth in (32, 64, 128):
                alpha = albedo.outputs['Alpha']
            if min(tint) < 1 and mode not in (4, 8):
                color = multiply(color, tint, x + 320, 300, '漫反射色')

        # Slots 2–4 include legacy reflection masks and sometimes even duplicate
        # albedos. Keep them editable without treating them as PBR maps.
        y = -850 if baked else -290
        for slot, name in enumerate(others, 1):
            if name:
                layer = f'Extra {slot}' if not baked and slot <= extra else 'Albedo'
                texture(name, layer, x, y, f'辅助贴图 · XX {slot + 1}')
                y -= 360

        if baked:
            light = texture(_LIGHTMAP, 'Extra 1', -1500, -460, 'RFX · 辐照度')
            if light.image:
                # R/G/B are independent visibility, daylight and lamp masks.
                # Reconstruct the daytime incident color rather than tinting
                # geometry red with the raw packed channels.
                split = node('SeparateColor', -1190, -460, '分离光照通道')
                link(light.outputs[0], split.inputs[0])
                incident = None
                for i, (label, gain) in enumerate((('环境遮蔽', (0.53, 0.51, 0.44)),
                                                   ('日光', (0.4, 0.309, 0.175)),
                                                   ('灯光', (0.154, 0.097, 0.047)))):
                    add = node('VectorMath', -970 + i * 225, -460, label)
                    add.operation = 'MULTIPLY_ADD'
                    link(split.outputs[i], add.inputs[0])
                    add.inputs[1].default_value = gain
                    if incident is None:
                        add.inputs[2].default_value = (0.47, 0.49, 0.56)
                    else:
                        link(incident, add.inputs[2])
                    incident = add.outputs[0]
                color = multiply(color, incident, -280, 300, '烘焙光照') if color else multiply(incident, tint, -280, 300, '烘焙光照')

        out = node('OutputMaterial', 360, 300, '表面')
        if mode in (4, 8) or opacity < .96:
            # Decals, lip tint and glass are translucent, not binary cutouts.
            material.surface_render_method = 'BLENDED'
            material.use_transparency_overlap = False
        if mode == 4:
            # Additive decals and eye glints: black is transparent, not black paint.
            shader = node('AddShader', 120, 300, '叠加高光')
            transparent = node('BsdfTransparent', -120, 300, '透射背景')
            emit = node('Emission', -120, 110, '发光贴花')
            link(transparent.outputs[0], shader.inputs[0])
            link(emit.outputs[0], shader.inputs[1])
            if color:
                link(color, emit.inputs['Color'])
            else:
                emit.inputs['Color'].default_value = tint
            opacity *= {1: 0.35, 9: 0.37, 11: 0.23, 15: 0.105}.get(finish, 0.62)
            coverage = emit.inputs['Strength']
        else:
            shader = node('BsdfPrincipled', 0, 300, 'JS3 · 表面')
            inputs = shader.inputs
            if mode == 8:
                if color:
                    red = node('SeparateColor', -260, 300, '阴影遮罩')
                    link(color, red.inputs[0])
                    if alpha:
                        mask = node('Math', -260, 40, '阴影透明度')
                        mask.operation = 'MULTIPLY'
                        link(red.outputs[0], mask.inputs[0])
                        link(alpha, mask.inputs[1])
                        alpha = mask.outputs[0]
                    else:
                        alpha = red.outputs[0]
                opacity *= 0.44 if finish else 0.74
                inputs['Base Color'].default_value = (0.009, 0.005, 0.011, 1)
                inputs['Specular IOR Level'].default_value = 0
                inputs['Metallic'].default_value = 0
            else:
                name = source.name.lower()
                eye = any(k in name for k in ('hitomi', 'mesiro', 'mehi'))
                hair = self.role == 'HAIR' or 'kami' in name
                skin = self.role in ('HEAD', 'BODY') or 'hada' in name or 'kao' in name
                roughness = max(0.35, min(0.8, (2 / (2 + max(source.power, 0))) ** 0.25))
                if eye or hair or skin:
                    roughness = 0.43 if eye else 0.54 if hair else 0.67
                elif 'glass' in name:
                    roughness = 0.12
                roughness, metallic = _FINISH.get(finish, (roughness, 0))
                material.roughness = inputs['Roughness'].default_value = roughness
                material.metallic = inputs['Metallic'].default_value = metallic
                specular = max(source.specular[:3])
                inputs['Specular IOR Level'].default_value = 0.04 if eye else min(0.5, 0.11 + specular * 0.55)
                for socket in ('Base Color', 'Emission Color'):
                    if color:
                        link(color, inputs[socket])
                    else:
                        inputs[socket].default_value = tint
                # A restrained fill keeps pre-lit textures readable in dim scenes.
                fill = 0.55 if eye else 0.32 if skin or hair else 0.23
                if finish in (10, 11, 15, 16, 17):
                    fill = 0.8
                inputs['Emission Strength'].default_value = max(fill, min(1, max(source.emissive[:3])))
            coverage = inputs['Alpha']

        if alpha is None:
            coverage.default_value = opacity
        else:
            if opacity != 1:
                scale = node('Math', -260, -200, '不透明度')
                scale.operation = 'MULTIPLY'
                link(alpha, scale.inputs[0])
                scale.inputs[1].default_value = opacity
                alpha = scale.outputs[0]
            link(alpha, coverage)
        link(shader.outputs[0], out.inputs['Surface'])
        active = albedo or shader
        active.select = True
        tree.nodes.active = active
        return material
