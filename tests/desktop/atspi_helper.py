#!/usr/bin/env python3
"""AT-SPI2 query helper for FreeSky desktop integration tests."""

import argparse
import json
import sys
import time
import warnings
import gi

warnings.filterwarnings("ignore", category=DeprecationWarning)

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402


def iter_tree(node, depth: int = 0, max_depth: int = 40):
    if node is None or depth > max_depth:
        return
    yield node
    try:
        count = node.get_child_count()
    except Exception:
        return
    for i in range(count):
        try:
            child = node.get_child_at_index(i)
        except Exception:
            continue
        yield from iter_tree(child, depth + 1, max_depth)


def is_showing(node) -> bool:
    try:
        ss = node.get_state_set()
        return ss.contains(Atspi.StateType.SHOWING) and ss.contains(Atspi.StateType.VISIBLE)
    except Exception:
        return False


def get_desktop_apps():
    desktop = Atspi.get_desktop(0)
    apps = []
    if desktop is None:
        return apps
    for i in range(desktop.get_child_count()):
        try:
            app = desktop.get_child_at_index(i)
            if app is not None:
                apps.append(app)
        except Exception:
            continue
    return apps


def find_windows(app_filter: str | None = None, showing_only: bool = True):
    windows = []
    for app in get_desktop_apps():
        try:
            app_name = app.get_name() or ""
        except Exception:
            app_name = ""
        if app_filter and app_filter.lower() not in app_name.lower():
            continue
        for i in range(app.get_child_count()):
            try:
                win = app.get_child_at_index(i)
            except Exception:
                continue
            if win is None:
                continue
            if showing_only and not is_showing(win):
                continue
            try:
                wname = win.get_name() or ""
            except Exception:
                wname = ""
            windows.append((app_name, wname, win))
    return windows


def collect_texts(root) -> list[str]:
    out = []
    for node in iter_tree(root):
        if not is_showing(node):
            continue
        try:
            name = (node.get_name() or "").strip()
        except Exception:
            name = ""
        if name:
            out.append(name)
        try:
            text_iface = node.get_text_iface()
            if text_iface is not None:
                length = text_iface.get_character_count()
                if 0 < length < 2000:
                    val = (text_iface.get_text(0, length) or "").strip()
                    if val and val != name:
                        out.append(val)
        except Exception:
            pass
    return out


def cmd_list_windows(args) -> int:
    wins = find_windows(args.app, showing_only=not args.all)
    result = [{"app": a, "window": w} for a, w, _ in wins]
    print(json.dumps(result))
    return 0


def cmd_wait_window(args) -> int:
    deadline = time.monotonic() + args.timeout
    want_visible = not args.gone
    while time.monotonic() < deadline:
        wins = find_windows(args.app, showing_only=True)
        present = any(args.name.lower() in w.lower() for _, w, _ in wins)
        if present == want_visible:
            return 0
        time.sleep(0.08)
    print(
        f"timeout waiting for window '{args.name}' visible={want_visible}; "
        f"current={[(a, w) for a, w, _ in find_windows(args.app, showing_only=True)]}",
        file=sys.stderr,
    )
    return 1


def cmd_wait_text(args) -> int:
    deadline = time.monotonic() + args.timeout
    want_present = not args.gone
    last_texts: list[str] = []
    while time.monotonic() < deadline:
        texts: list[str] = []
        for _, w, win in find_windows(args.app, showing_only=True):
            if args.window and args.window.lower() not in w.lower():
                continue
            texts.extend(collect_texts(win))
        last_texts = texts
        present = any(args.text in t for t in texts)
        if present == want_present:
            return 0
        time.sleep(0.08)
    print(
        f"timeout waiting for text '{args.text}' present={want_present}; "
        f"window={args.window!r}; texts={last_texts}",
        file=sys.stderr,
    )
    return 1


def cmd_dump_texts(args) -> int:
    out = {}
    for _, w, win in find_windows(args.app, showing_only=True):
        if args.window and args.window.lower() not in w.lower():
            continue
        out[w] = collect_texts(win)
    print(json.dumps(out, indent=2))
    return 0


def cmd_check_focus(args) -> int:
    for _, w, win in find_windows(args.app, showing_only=True):
        if args.window and args.window.lower() not in w.lower():
            continue
        for node in iter_tree(win):
            if not is_showing(node):
                continue
            try:
                ss = node.get_state_set()
                if ss.contains(Atspi.StateType.FOCUSED):
                    name = (node.get_name() or "").strip()
                    sensitive = ss.contains(Atspi.StateType.SENSITIVE)
                    print(json.dumps({"window": w, "focused": name, "sensitive": sensitive}))
                    if args.expect and args.expect not in name:
                        return 1
                    return 0
            except Exception:
                continue
    print(json.dumps({"window": args.window, "focused": None}))
    return 1 if args.expect else 0


def cmd_click_widget(args) -> int:
    for _, w, win in find_windows(args.app, showing_only=True):
        if args.window and args.window.lower() not in w.lower():
            continue
        for node in iter_tree(win):
            if not is_showing(node):
                continue
            try:
                name = (node.get_name() or "").strip()
            except Exception:
                name = ""
            # The text on a button has the same name, and actions of its own that press nothing.
            if args.name == name and node.get_role() != Atspi.Role.LABEL:
                action = node.get_action_iface()
                if action is not None and action.get_n_actions() > 0:
                    action.do_action(0)
                    return 0
    print(f"widget '{args.name}' not found in window '{args.window}'", file=sys.stderr)
    return 1


def cmd_widget_extents(args) -> int:
    for _, w, win in find_windows(args.app, showing_only=True):
        if args.window and args.window.lower() not in w.lower():
            continue
        for node in iter_tree(win):
            if not is_showing(node):
                continue
            try:
                name = (node.get_name() or "").strip()
            except Exception:
                name = ""
            if args.name == name:
                comp = node.get_component_iface()
                if comp is not None:
                    # Wayland tells nobody where a window is, so on the screen everything is at 0, 0.
                    kind = Atspi.CoordType.WINDOW if args.in_window else Atspi.CoordType.SCREEN
                    ext = comp.get_extents(kind)
                    print(json.dumps({"x": ext.x, "y": ext.y, "w": ext.width, "h": ext.height}))
                    return 0
    print(f"widget '{args.name}' extents not found", file=sys.stderr)
    return 1


def main() -> int:
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="cmd", required=True)

    p = sub.add_parser("list-windows")
    p.add_argument("--app", default=None)
    p.add_argument("--all", action="store_true")
    p.set_defaults(func=cmd_list_windows)

    p = sub.add_parser("wait-window")
    p.add_argument("--app", default=None)
    p.add_argument("--name", required=True)
    p.add_argument("--timeout", type=float, default=12.0)
    p.add_argument("--gone", action="store_true")
    p.set_defaults(func=cmd_wait_window)

    p = sub.add_parser("wait-text")
    p.add_argument("--app", default=None)
    p.add_argument("--window", default=None)
    p.add_argument("--text", required=True)
    p.add_argument("--timeout", type=float, default=12.0)
    p.add_argument("--gone", action="store_true")
    p.set_defaults(func=cmd_wait_text)

    p = sub.add_parser("dump-texts")
    p.add_argument("--app", default=None)
    p.add_argument("--window", default=None)
    p.set_defaults(func=cmd_dump_texts)

    p = sub.add_parser("check-focus")
    p.add_argument("--app", default=None)
    p.add_argument("--window", default=None)
    p.add_argument("--expect", default=None)
    p.set_defaults(func=cmd_check_focus)

    p = sub.add_parser("click-widget")
    p.add_argument("--app", default=None)
    p.add_argument("--window", default=None)
    p.add_argument("--name", required=True)
    p.set_defaults(func=cmd_click_widget)

    p = sub.add_parser("widget-extents")
    p.add_argument("--in-window", action="store_true")
    p.add_argument("--app", default=None)
    p.add_argument("--window", default=None)
    p.add_argument("--name", required=True)
    p.set_defaults(func=cmd_widget_extents)

    args = parser.parse_args()
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
