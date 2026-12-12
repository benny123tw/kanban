import filecmp
import os
import re
import subprocess
import sys

from ds_store import DSStore
from mac_alias import Alias

mount, app, settings_path = sys.argv[1:4]

settings = {"defines": {"app": app, "resources": ""}}
with open(settings_path) as f:
    exec(f.read(), settings)

problems = []
with DSStore.open(os.path.join(mount, ".DS_Store"), "r") as store:
    records = {(entry.filename, entry.code.decode()): entry.value for entry in store}

view = records.get((".", "icvp"), {})
if view.get("backgroundType") != 2:
    problems.append("the window has no background picture")
else:
    target = Alias.from_bytes(view["backgroundImageAlias"]).target
    if target.posix_path != "/.background.tiff" or target.folder_cnid != 2:
        problems.append(f"the background picture points at {target.posix_path!r}")
if view.get("iconSize") != settings["icon_size"]:
    problems.append(f"the icon size is {view.get('iconSize')}")
if view.get("textSize") != settings["text_size"]:
    problems.append(f"the label size is {view.get('textSize')}")
if view.get("arrangeBy") != "none":
    problems.append("the icons are arranged automatically")
if records.get((".", "icvl")) != b"icnv":
    problems.append("the window does not open in icon view")

(x, y), (width, height) = settings["window_rect"]
window = records.get((".", "bwsp"), {})
for flag in ("ShowToolbar", "ShowStatusBar", "ShowSidebar", "ShowPathbar"):
    if window.get(flag) is not False:
        problems.append(f"{flag} is {window.get(flag)}")
bounds = window.get("WindowBounds")
if bounds != f"{{{{{x}, {y}}}, {{{width}, {height}}}}}":
    problems.append(f"the window bounds are {bounds}")

for name, position in settings["icon_locations"].items():
    found = records.get((name, "Iloc"))
    if found != position:
        problems.append(f"{name} is at {found}, not {position}")

sizes = subprocess.run(
    ["tiffutil", "-info", os.path.join(mount, ".background.tiff")],
    capture_output=True, text=True, check=True,
).stdout
found_sizes = {(int(w), int(h)) for w, h in re.findall(r"Image Width: (\d+) Image Length: (\d+)", sizes)}
if found_sizes != {(width, height), (width * 2, height * 2)}:
    problems.append(f"the background images are {sorted(found_sizes)}")

app_icon = os.path.join(app, "Contents", "Resources", "AppIcon.icns")
if not filecmp.cmp(os.path.join(mount, ".VolumeIcon.icns"), app_icon, shallow=False):
    problems.append("the volume icon is not the app icon")

if problems:
    print("The DMG install window layout is wrong: " + "; ".join(problems) + ".", file=sys.stderr)
    sys.exit(1)
