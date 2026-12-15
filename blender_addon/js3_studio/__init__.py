"""JS3 Studio: direct access to local game assets in Blender."""


def register():
    from . import panel
    panel.register()


def unregister():
    from . import panel
    panel.unregister()
