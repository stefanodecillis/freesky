#!/usr/bin/env python3
"""Puts the icons of `assets` where the applications take them from. Run it after changing one:

    scripts/dev.sh scripts/icons.py           writes them
    scripts/dev.sh scripts/icons.py --check   says whether they are up to date
"""
import ctypes, pathlib, re, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
HICOLOR = ROOT / "crates/freesky-gtk/data/icons/hicolor"
APP = "io.github.freesky.FreeSky"


def draw(svg, out, width):
    """With librsvg, which GTK brings along."""
    cairo, rsvg = ctypes.CDLL("libcairo.so.2"), ctypes.CDLL("librsvg-2.so.2")
    pointer = ctypes.c_void_p
    box = (ctypes.c_double * 4)(0, 0, width, width)
    for function in (cairo.cairo_image_surface_create, cairo.cairo_create, rsvg.rsvg_handle_new_from_data):
        function.restype = pointer
    data, error = svg.encode(), pointer()
    handle = rsvg.rsvg_handle_new_from_data(data, ctypes.c_size_t(len(data)), ctypes.byref(error))
    surface = cairo.cairo_image_surface_create(0, width, width)
    context = cairo.cairo_create(pointer(surface))
    if not handle or not rsvg.rsvg_handle_render_document(pointer(handle), pointer(context), box, ctypes.byref(error)):
        sys.exit(f"{out.name} cannot be drawn")
    if cairo.cairo_surface_write_to_png(pointer(surface), str(out).encode()):
        sys.exit(f"{out} cannot be written")


def swift():
    """As text in the program, so that no file can be missing beside it."""
    icons = sorted((ASSETS / "icons").glob("*.svg"))
    cases = "\n".join(f'    static let {icon.stem} = #"""\n{icon.read_text().rstrip()}\n"""#' for icon in icons)
    # In Swift the text begins where the closing quotes stand.
    return f"// Written by scripts/icons.py from assets/icons.\n\nenum IconArt {{\n{cases}\n}}\n"


def symbolic():
    """GTK gives it the colour of the text, and takes the opacity from here."""
    return (ASSETS / "icons/mark.svg").read_text().replace("#fff", "#2e3436")


def linux():
    """Without the margin that macOS wants around it."""
    return re.sub(r'viewBox="[^"]*"', 'viewBox="68 68 888 888"', (ASSETS / "icon.svg").read_text(), count=1)


texts = {
    ROOT / "macos/Sources/FreeSkyApp/IconArt.swift": swift(),
    HICOLOR / f"scalable/apps/{APP}.svg": linux(),
    HICOLOR / f"symbolic/apps/{APP}-symbolic.svg": symbolic(),
}
if "--check" in sys.argv:
    old = [str(path.relative_to(ROOT)) for path, text in texts.items() if not path.exists() or path.read_text() != text]
    with tempfile.TemporaryDirectory() as directory:
        picture = pathlib.Path(directory, "icon.png")
        draw((ASSETS / "icon.svg").read_text(), picture, 1024)
        if picture.read_bytes() != (ASSETS / "icon-1024.png").read_bytes():
            old.append("assets/icon-1024.png")
    sys.exit(f"Run scripts/icons.py, these are old: {', '.join(old)}" if old else 0)
for path, text in texts.items():
    path.write_text(text)
draw((ASSETS / "icon.svg").read_text(), ASSETS / "icon-1024.png", 1024)
