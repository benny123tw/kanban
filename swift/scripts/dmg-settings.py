import os.path

app = defines["app"]
resources = defines["resources"]

format = "UDZO"
filesystem = "HFS+"
files = [(app, "Kanban.app")]
symlinks = {"Applications": "/Applications"}
icon = os.path.join(app, "Contents", "Resources", "AppIcon.icns")

background = os.path.join(resources, "DMGBackground.png")
# Finder reads the origin from the bottom-left of the screen.
window_rect = ((200, 400), (660, 400))
show_toolbar = False
show_status_bar = False
show_sidebar = False
show_pathbar = False
default_view = "icon-view"
icon_size = 128
text_size = 13
arrange_by = None
icon_locations = {"Kanban.app": (170, 177), "Applications": (490, 177)}
