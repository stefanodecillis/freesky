#!/usr/bin/env python3
"""Puts the icons of `assets` where the applications take them from. Run it after changing one:

    scripts/dev.sh scripts/icons.py           writes them
    scripts/dev.sh scripts/icons.py --check   says whether they are up to date
"""
import ctypes, pathlib, re, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
HICOLOR = ROOT / "crates/freesky-gtk/data/icons/hicolor"
APP = "dev.freesky.FreeSky"


def spaced(svg):
    """macOS misreads the two flags of an arc if they stand right before the next number, as in "0 014.45"."""
    number = r"[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?"
    one = rf"\s*,?\s*({number})\s*,?\s*({number})\s*,?\s*({number})\s*,?\s*([01])\s*,?\s*([01])\s*,?\s*({number})\s*,?\s*({number})"
    arcs = re.compile(rf"([aA])((?:{one})+)")
    paths = re.compile(r'( d=")([^"]*)(")')
    in_words = lambda arc: arc[1] + " ".join(" ".join(m.groups()) for m in re.finditer(one, arc[2]))
    return paths.sub(lambda path: path[1] + arcs.sub(in_words, path[2]) + path[3], svg)


def draw(svg, out, width):
    """With librsvg, which GTK brings along. Returns how much of the square is covered."""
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
    cairo.cairo_image_surface_get_data.restype = pointer
    dots = ctypes.string_at(cairo.cairo_image_surface_get_data(pointer(surface)), width * width * 4)
    return sum(dots[3::4]) / 255 / width**2


def swift():
    """As text in the program, so that no file can be missing beside it."""
    icons = sorted((ASSETS / "icons").glob("*.svg"))
    # In Swift the text begins where the closing quotes stand.
    cases = "\n".join(f'    static let {icon.stem} = #"""\n{spaced(icon.read_text().rstrip())}\n"""#' for icon in icons)
    with tempfile.TemporaryDirectory() as directory:
        covered = [(icon.stem, draw(icon.read_text(), pathlib.Path(directory, "icon.png"), 192)) for icon in icons]
    parts = "\n".join(f'        "{name}": {part:.4f},' for name, part in covered)
    return (f"// Written by scripts/icons.py from assets/icons. The licence of the marks of services is there, too.\n\nenum IconArt {{\n{cases}\n\n"
            "    /// How much of its square each one covers, for the test whether macOS draws all of it.\n"
            f"    static let covers: [String: Double] = [\n{parts}\n    ]\n}}\n")


def symbolic():
    """GTK gives it the colour of the text, and takes the opacity from here."""
    return (ASSETS / "icons/mark.svg").read_text().replace("#fff", "#2e3436")


def symbolic_ready():
    """The same with a dot, for the tray while a new version waits. The arrow leaves this corner free, with a gap."""
    return symbolic().replace("</svg>", '<circle fill="#2e3436" cx="17.2" cy="17.2" r="3.5"/>\n</svg>')


def linux():
    """Without the margin that macOS wants around it."""
    return re.sub(r'viewBox="[^"]*"', 'viewBox="68 68 888 888"', (ASSETS / "icon.svg").read_text(), count=1)


PICTURES = {"icon.svg": ("icon-1024.png", 1024), "icon-small.svg": ("icon-small-64.png", 64)}
texts = {
    ROOT / "macos/Sources/FreeSkyApp/IconArt.swift": swift(),
    HICOLOR / f"scalable/apps/{APP}.svg": linux(),
    HICOLOR / f"symbolic/apps/{APP}-symbolic.svg": symbolic(),
    HICOLOR / f"symbolic/apps/{APP}-update-symbolic.svg": symbolic_ready(),
}
if "--check" in sys.argv:
    old = [str(path.relative_to(ROOT)) for path, text in texts.items() if not path.exists() or path.read_text() != text]
    with tempfile.TemporaryDirectory() as directory:
        for drawing, (picture, width) in PICTURES.items():
            draw((ASSETS / drawing).read_text(), pathlib.Path(directory, picture), width)
            if pathlib.Path(directory, picture).read_bytes() != (ASSETS / picture).read_bytes():
                old.append(f"assets/{picture}")
    sys.exit(f"Run scripts/icons.py, these are old: {', '.join(old)}" if old else 0)
for path, text in texts.items():
    path.write_text(text)
for drawing, (picture, width) in PICTURES.items():
    draw((ASSETS / drawing).read_text(), ASSETS / picture, width)
