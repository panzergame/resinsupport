"""dmgbuild settings for the ResinSupport disk image (packaging/macos/package.sh).

Passed with -D app=<ResinSupport.app> -D icns=<volume icon>. dmgbuild writes the Finder layout
(window, icon positions) straight into the image, so the build needs no Finder session and no
AppleScript. Adapted from SolidCraft's assets/platforms/macos/dmg/settings.py (MIT OR Apache-2.0)
at cd1d2449b, without the background art.
"""
import os

width, height = 540, 360

format = "UDZO"
filesystem = "HFS+"
# `dmgbuild -D` values arrive in `defines`.
files = [defines["app"]]  # noqa: F821
symlinks = {"Applications": "/Applications"}
icon = defines["icns"]  # noqa: F821

show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
default_view = "icon-view"
arrange_by = None
# The rectangle is the whole window: the title bar sits above the content area.
window_rect = ((260, 260), (width, height + 32))
icon_size = 128
text_size = 12
label_pos = "bottom"
icon_locations = {
    os.path.basename(defines["app"]): (140, 170),  # noqa: F821
    "Applications": (400, 170),
}
