#!/usr/bin/env python3
"""The twin of virtual-input.py for X11: types and points through libXtst, and takes pictures.

lib/x11.sh starts it, with DISPLAY set. That file puts an Xvfb in the place of sway for live.sh and drive.sh.

Prints `ready`, then answers each line on stdin with `ok` once the X server has handled it, or `error: ...`:
    window                        the window of clerse is on this display; it gets the keyboard, as from a window manager
    move X Y | down B | up B      px of that window; B: left, middle or right
    keys ARGS                     as virtual-input.py takes them
    picture PATH                  the whole screen as a PNG
Python 3.10+ with libX11 and libXtst. Exits 0 when stdin closes."""

import ctypes
import importlib
import sys
import time
import zlib
from ctypes import POINTER, Structure, byref, c_char_p, c_int, c_long, c_ubyte, c_uint, c_ulong, c_void_p
from struct import pack

from film import chunk

parse_keys = importlib.import_module("virtual-input").parse_keys
BUTTONS = {"left": 1, "middle": 2, "right": 3}
SHIFT = 42
EVDEV = 8  # an X key code is the kernel's plus 8, under the evdev rules
KNOWN_KEYS = {0x61: 30, 0xFF0D: 28, 0xFFE3: 29}  # keysyms of a, Return and Control_L, and the kernel's codes
VIEWABLE, Z_PIXMAP, REVERT_TO_PARENT = 2, 2, 2


class ClassHint(Structure):
    _fields_ = [("name", c_char_p), ("cls", c_char_p)]


class Attributes(Structure):
    _fields_ = [
        *((n, c_int) for n in ("x", "y", "width", "height", "border", "depth")), ("visual", c_void_p), ("root", c_ulong),
        *((n, c_int) for n in ("cls", "bit_gravity", "win_gravity", "backing_store")),
        ("planes", c_ulong), ("pixel", c_ulong), ("save_under", c_int), ("colormap", c_ulong), ("installed", c_int),
        ("map_state", c_int), ("masks", c_long * 3), ("override", c_int), ("screen", c_void_p),
    ]  # fmt: skip


class Image(Structure):
    _fields_ = [
        *((n, c_int) for n in ("width", "height", "xoffset", "format")), ("data", POINTER(c_ubyte)),
        *((n, c_int) for n in ("byte_order", "unit", "bit_order", "pad", "depth", "stride", "bits")),
    ]  # fmt: skip


X = ctypes.CDLL("libX11.so.6")
T = ctypes.CDLL("libXtst.so.6")
X.XOpenDisplay.restype = c_void_p
X.XDefaultRootWindow.restype = c_ulong
X.XGetImage.restype = POINTER(Image)
ON_ERROR = ctypes.CFUNCTYPE(c_int, c_void_p, c_void_p)(lambda *_: 0)


class Screen:
    def __init__(self):
        X.XSetErrorHandler(ON_ERROR)
        display = X.XOpenDisplay(None)
        if not display:
            sys.exit("x11-input: no X display")
        self.display = c_void_p(display)
        self.root = c_ulong(X.XDefaultRootWindow(self.display))
        self.window = None
        for keysym, code in KNOWN_KEYS.items():
            if X.XKeysymToKeycode(self.display, c_ulong(keysym)) != code + EVDEV:
                sys.exit("x11-input: the X server's keyboard does not have the evdev key codes")

    def sync(self):
        X.XSync(self.display, 0)

    def attributes(self, window):
        found = Attributes()
        return found if X.XGetWindowAttributes(self.display, window, byref(found)) else None

    def children(self, window):
        root, parent, count, found = c_ulong(), c_ulong(), c_uint(), POINTER(c_ulong)()
        if not X.XQueryTree(self.display, window, byref(root), byref(parent), byref(found), byref(count)) or not found:
            return []
        windows = [c_ulong(found[i]) for i in range(count.value)]
        X.XFree(found)
        return windows

    def is_clerse(self, window):
        hint = ClassHint()
        shown = self.attributes(window)
        return bool(
            shown and shown.map_state == VIEWABLE
            and X.XGetClassHint(self.display, window, byref(hint)) and hint.cls == b"clerse"
        )  # fmt: skip

    def find_window(self):
        self.window = next(filter(self.is_clerse, self.children(self.root)), None)
        if not self.window:
            return "no window of clerse on this display"
        X.XSetInputFocus(self.display, self.window, REVERT_TO_PARENT, c_ulong(0))

    def move(self, x, y):
        if not self.window:
            return "move before a window was found"
        at_x, at_y, child = c_int(), c_int(), c_ulong()
        X.XTranslateCoordinates(self.display, self.window, self.root, x, y, byref(at_x), byref(at_y), byref(child))
        T.XTestFakeMotionEvent(self.display, -1, at_x, at_y, c_ulong(0))

    def button(self, number, down):
        T.XTestFakeButtonEvent(self.display, number, down, c_ulong(0))

    def key(self, code, down):
        T.XTestFakeKeyEvent(self.display, code + EVDEV, down, c_ulong(0))

    def type_keys(self, text):
        try:
            steps = parse_keys(text)
        except (KeyError, ValueError, StopIteration) as e:
            return f"bad keys {text!r}: {type(e).__name__} {e}"
        delay = 0.01
        for verb, value in steps:
            if verb == "key":
                code, shifted = value
                for key, down in [(SHIFT, 1)] * bool(shifted) + [(code, 1), (code, 0)] + [(SHIFT, 0)] * bool(shifted):
                    self.key(key, down)
                self.sync()
                time.sleep(delay)
            elif verb == "sleep":
                time.sleep(value)
            elif verb == "delay":
                delay = value
            else:
                self.key(value[1], verb == "down")

    def picture(self, path):
        size = self.attributes(self.root)
        got = X.XGetImage(self.display, self.root, 0, 0, size.width, size.height, c_ulong(0xFFFFFF), Z_PIXMAP)
        if not got or got.contents.bits != 32 or got.contents.byte_order != 0:
            return "the screen cannot be read as 32 bits a pixel"
        image = got.contents
        raw = ctypes.string_at(image.data, image.stride * image.height)
        X.XDestroyImage(got)
        rgb = bytearray(size.width * size.height * 3)
        for channel in range(3):
            rgb[channel::3] = raw[2 - channel :: 4]
        rows = b"".join(b"\0" + rgb[at : at + size.width * 3] for at in range(0, len(rgb), size.width * 3))
        with open(path, "wb") as file:
            file.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", pack(">IIBBBBB", size.width, size.height, 8, 2, 0, 0, 0)))
            file.write(chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))

    def run(self, line):
        if line.startswith("keys "):
            return self.type_keys(line.removeprefix("keys "))
        if line.startswith("picture "):
            return self.picture(line.removeprefix("picture "))
        match line.split():
            case ["window"]:
                return self.find_window()
            case ["move", x, y] if x.isdecimal() and y.isdecimal():
                return self.move(int(x), int(y))
            case ["down" | "up" as verb, button] if button in BUTTONS:
                return self.button(BUTTONS[button], verb == "down")
        return f"bad command {line!r}"


def main():
    screen = Screen()
    print("ready", flush=True)
    for line in sys.stdin:
        error = screen.run(line.rstrip("\n"))
        screen.sync()
        print("ok" if error is None else f"error: {error}", flush=True)


if __name__ == "__main__":
    main()
