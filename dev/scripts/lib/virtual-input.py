#!/usr/bin/env python3
"""A virtual pointer and keyboard for a (headless) wlroots compositor, driven line by line on stdin.

    virtual-input.py WIDTH HEIGHT     (the output layout's size in logical px)

Commands, one per line; each is answered on stdout with `ok` once the compositor has handled it
(a wl_display.sync round trip: the events are on their way to the client, which may not have
drawn the result yet), or `error: ...`:
    move X Y      put the pointer at X Y (layout px, integers): one absolute motion
    down B / up B press / release button B: left, middle or right
    wheel DY      a turn of a mouse wheel: 15 for each notch, as a real one sends (signed; positive scrolls down)
    scroll DY     DY px of a touchpad's vertical scroll (gpui makes 3 px of each)
    keys ARGS     type; ARGS as wtype takes them, split as a shell would (quotes keep spaces): a word is typed,
                  -k NAME one key, -M MOD / -m MOD press / release a modifier, -s MS a pause, -d MS the pause after
                  each key (10). A US keyboard: a character it does not have is an error, and nothing is typed.

Why a device of our own: a headless sway has no input devices, so its seat has no pointer and
clients never bind a wl_pointer. `swaymsg seat seat0 cursor set|press|release` is not enough
even once a device exists: `cursor set` warps without a motion event, so while a button is held
(sway's "down" state) the client gets no motion at all and a drag never moves (checked against
gpui's WAYLAND_DEBUG log: only wl_pointer.frame() between press and release). Events sent by a
zwlr_virtual_pointer_v1 go through the compositor's normal pointer path, drags included.

Why one keyboard that stays, not a `wtype` per text: each wtype brings a new keyboard and keymap and takes them away
again. The client drops keys while it switches, and forgets a button the pointer holds.

Python 3.10+ (`match`), standard library only: it speaks the Wayland wire format (u32 words in the host's byte order; a
message is object id, then size << 16 | opcode, then the arguments; strings are length-prefixed,
NUL-ended and padded to 4 bytes). Prints `ready` once the device exists. Exits 0 when stdin closes or the
compositor hangs up, 1 on a protocol error.
"""

import os
import select
import shlex
import socket
import struct
import sys
import time

DISPLAY = 1  # wl_display is always object 1; the ids this client makes count up from 2
MANAGER = "zwlr_virtual_pointer_manager_v1"
KEY_MANAGER = "zwp_virtual_keyboard_manager_v1"
# zwlr_virtual_pointer_v1 request opcodes (wlr-virtual-pointer-unstable-v1.xml)
MOTION_ABSOLUTE, BUTTON, AXIS, FRAME, AXIS_SOURCE, AXIS_DISCRETE = 1, 2, 3, 4, 5, 7
NOTCH = 15  # the axis value of one wheel notch (libinput: 15 degrees)
# Linux input event codes (linux/input-event-codes.h)
BUTTONS = {"left": 0x110, "right": 0x111, "middle": 0x112}
# zwp_virtual_keyboard_v1 request opcodes (virtual-keyboard-unstable-v1.xml)
KEYMAP, KEY, MODIFIERS = 0, 1, 2
# The keymap by name: the compositor compiles it and hands the client the whole of it.
KEYMAP_TEXT = b"""xkb_keymap {
  xkb_keycodes { include "evdev+aliases(qwerty)" };
  xkb_types { include "complete" };
  xkb_compat { include "complete" };
  xkb_symbols { include "pc+us+inet(evdev)" };
};\0"""
MODS = {"shift": (1, 42), "ctrl": (4, 29), "alt": (8, 56), "logo": (64, 125)}  # xkb mask, key code
ROWS = [  # US keys from their first key code: plain, with Shift
    (2, "1234567890-=", "!@#$%^&*()_+"),
    (16, "qwertyuiop[]", "QWERTYUIOP{}"),
    (30, "asdfghjkl;'`", 'ASDFGHJKL:"~'),
    (43, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
    (57, " ", " "),
]
CHARS = {}  # character -> (key code, needs Shift)
for first, plain, shifted in ROWS:
    CHARS |= {ch: (first + i, True) for i, ch in enumerate(shifted)}
    CHARS |= {ch: (first + i, False) for i, ch in enumerate(plain)}
NAMES = {  # xkb key names that are no single character
    "Escape": 1, "BackSpace": 14, "Tab": 15, "Return": 28, "Shift_L": 42, "Home": 102, "Up": 103, "Prior": 104,
    "Left": 105, "Right": 106, "End": 107, "Down": 108, "Next": 109, "Delete": 111,
    **{f"F{n}": 58 + n for n in range(1, 11)}, "F11": 87, "F12": 88,
}  # fmt: skip
NAMED_CHARS = {
    "space": " ", "less": "<", "greater": ">", "semicolon": ";", "slash": "/", "question": "?", "comma": ",",
    "period": ".", "minus": "-", "plus": "+", "equal": "=", "bracketleft": "[", "bracketright": "]",
}  # fmt: skip


def string(s):
    b = s.encode() + b"\0"
    return struct.pack("=I", len(b)) + b + b"\0" * (-len(b) % 4)


def read_string(body, at):
    (n,) = struct.unpack_from("=I", body, at)
    return body[at + 4 : at + 4 + n - 1].decode(), at + 4 + n + (-n % 4)


def is_int(s):
    """A non-negative decimal integer in ASCII digits (str.isdigit alone also takes "²")."""
    return s.isascii() and s.isdigit()


def now_ms():
    return int(time.monotonic() * 1000) & 0xFFFFFFFF


class Connection:
    def __init__(self):
        name = os.environ.get("WAYLAND_DISPLAY", "wayland-0")
        path = name if name.startswith("/") else os.path.join(os.environ["XDG_RUNTIME_DIR"], name)
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(path)
        self.next_id = 2

    def new_id(self):
        i = self.next_id
        self.next_id += 1
        return i

    def send(self, obj, opcode, *words, tail=b""):
        args = struct.pack(f"={len(words)}I", *words) + tail
        self.sock.sendall(struct.pack("=II", obj, (8 + len(args)) << 16 | opcode) + args)

    def send_keymap(self, keyboard):
        """zwp_virtual_keyboard_v1.keymap(format = xkb v1, fd, size): the fd travels beside the message."""
        fd = os.memfd_create("keymap")
        os.write(fd, KEYMAP_TEXT)
        message = struct.pack("=IIII", keyboard, 16 << 16 | KEYMAP, 1, len(KEYMAP_TEXT))
        socket.send_fds(self.sock, [message], [fd])
        os.close(fd)

    def recv_exact(self, n):
        buf = b""
        while len(buf) < n:
            chunk = self.sock.recv(n - len(buf))
            if not chunk:
                sys.exit(0)  # the compositor hung up: nothing left to point at
            buf += chunk
        return buf

    def event(self):
        """The next event as (object, opcode, body); exits on wl_display.error."""
        obj, word = struct.unpack("=II", self.recv_exact(8))
        body = self.recv_exact((word >> 16) - 8)
        if obj == DISPLAY and word & 0xFFFF == 0:  # wl_display.error(object, code, message)
            _, code = struct.unpack_from("=II", body)
            message, _ = read_string(body, 8)
            sys.exit(f"virtual-input: protocol error {code}: {message}")
        return obj, word & 0xFFFF, body

    def roundtrip(self, on_event=lambda *_: None):
        """wl_display.sync: returns once the compositor has handled everything sent before it,
        handing each event that arrives first to `on_event`."""
        callback = self.new_id()
        self.send(DISPLAY, 0, callback)
        while (e := self.event())[0] != callback:
            on_event(*e)


def create_devices(c):
    """The pointer and the keyboard on the default seat: their object ids."""
    registry = c.new_id()
    c.send(DISPLAY, 1, registry)  # wl_display.get_registry
    names = {}

    def on_global(obj, opcode, body):
        if obj == registry and opcode == 0:  # wl_registry.global(name, interface, version)
            (name,) = struct.unpack_from("=I", body)
            interface, _ = read_string(body, 4)
            names[interface] = name

    c.roundtrip(on_global)

    def bind(interface):
        if interface not in names:
            sys.exit(f"virtual-input: the compositor has no {interface}")
        new = c.new_id()
        # wl_registry.bind(name, new_id): an untyped new_id carries interface and version before it.
        c.send(registry, 0, names[interface], tail=string(interface) + struct.pack("=II", 1, new))
        return new

    manager, seat, key_manager = bind(MANAGER), bind("wl_seat"), bind(KEY_MANAGER)
    pointer, keyboard = c.new_id(), c.new_id()
    c.send(manager, 0, 0, pointer)  # create_virtual_pointer(seat = null: the default seat, id)
    c.send(key_manager, 0, seat, keyboard)  # create_virtual_keyboard(seat, id)
    c.send_keymap(keyboard)
    c.roundtrip()  # a refused bind or create arrives as wl_display.error before this returns
    # The seat takes a keyboard as its own at its first key, and an app started before that gets no keymap.
    press(c, keyboard, NAMES["Shift_L"], 0, 0)
    c.roundtrip()
    return pointer, keyboard


def press(c, keyboard, code, held, extra):
    """One key down and up, with `extra` modifiers added to the `held` ones for it."""
    if extra & ~held:
        c.send(keyboard, MODIFIERS, held | extra, 0, 0, 0)
    c.send(keyboard, KEY, now_ms(), code, 1)
    c.send(keyboard, KEY, now_ms(), code, 0)
    if extra & ~held:
        c.send(keyboard, MODIFIERS, held, 0, 0, 0)


def key_of(name):
    """(key code, modifier mask) of a key name or a character; KeyError for one there is not."""
    if name in NAMES:
        return NAMES[name], 0
    code, shift = CHARS[NAMED_CHARS.get(name, name)]
    return code, MODS["shift"][0] if shift else 0


def parse_keys(text):
    """The steps of a `keys` command, all checked before the first is sent: (verb, value)."""
    steps, words = [], iter(shlex.split(text))
    for word in words:
        match word:
            case "-k":
                steps.append(("key", key_of(next(words))))
            case "-M" | "-m":
                steps.append(("down" if word == "-M" else "up", MODS[next(words)]))
            case "-s" | "-d":
                steps.append(("sleep" if word == "-s" else "delay", int(next(words)) / 1000))
            case _:
                steps += [("key", key_of(ch)) for ch in word]
    return steps


def type_keys(c, keyboard, steps):
    held, delay = 0, 0.01
    for verb, value in steps:
        if verb == "key":
            press(c, keyboard, value[0], held, value[1])
            c.roundtrip()
            time.sleep(delay)
        elif verb == "sleep":
            time.sleep(value)
        elif verb == "delay":
            delay = value
        else:
            mask, code = value
            held = held | mask if verb == "down" else held & ~mask
            c.send(keyboard, KEY, now_ms(), code, 1 if verb == "down" else 0)
            c.send(keyboard, MODIFIERS, held, 0, 0, 0)
    c.roundtrip()


def run(c, pointer, keyboard, width, height, line):
    """Send one command's events; the error text for a bad command, else None."""
    if line.startswith("keys "):
        try:
            steps = parse_keys(line.removeprefix("keys "))
        except (KeyError, ValueError, StopIteration) as e:
            return f"bad keys {line.strip()!r}: {type(e).__name__} {e}"
        return type_keys(c, keyboard, steps)
    match line.split():
        case ["move", x, y] if is_int(x) and is_int(y):
            c.send(pointer, MOTION_ABSOLUTE, now_ms(), int(x), int(y), width, height)
        case ["down" | "up" as verb, button] if button in BUTTONS:
            c.send(pointer, BUTTON, now_ms(), BUTTONS[button], 1 if verb == "down" else 0)
        case ["wheel", dy] if is_int(dy.removeprefix("-")) and int(dy) and int(dy) % NOTCH == 0:
            c.send(pointer, AXIS_SOURCE, 0)  # wheel
            # axis_discrete(time, vertical = 0, wl_fixed value, notches). A wheel says its notches beside the
            # value; clients scroll by those (gpui drops a wheel's value without them).
            c.send(pointer, AXIS_DISCRETE, now_ms(), 0, (int(dy) * 256) & 0xFFFFFFFF, (int(dy) // NOTCH) & 0xFFFFFFFF)
        case ["scroll", dy] if dy.lstrip("-").isdigit():
            c.send(pointer, AXIS_SOURCE, 1)  # finger
            # axis(time, vertical = 0, wl_fixed value): 24.8 fixed point, signed, sent as its u32 bits
            c.send(pointer, AXIS, now_ms(), 0, (int(dy) * 256) & 0xFFFFFFFF)
        case _:
            return f"bad command {line.strip()!r} (move X Y, down B, up B, wheel DY, scroll DY, keys ARGS; B = left, middle, right; wheel: 15 per notch)"
    c.send(pointer, FRAME)
    c.roundtrip()
    return None


def main():
    if len(sys.argv) != 3 or not all(is_int(a) for a in sys.argv[1:]):
        sys.exit("usage: virtual-input.py WIDTH HEIGHT")
    width, height = int(sys.argv[1]), int(sys.argv[2])
    c = Connection()
    pointer, keyboard = create_devices(c)
    print("ready", flush=True)
    pending = b""  # stdin read raw, so select() never misses a line already sitting in a buffer
    while True:
        ready, _, _ = select.select([0, c.sock], [], [])
        if c.sock in ready:
            c.event()  # only leftovers (delete_id); a hang-up or a protocol error ends the process
            continue
        chunk = os.read(0, 4096)
        if not chunk:
            return
        *lines, pending = (pending + chunk).split(b"\n")
        for line in lines:
            error = run(c, pointer, keyboard, width, height, line.decode())
            print("ok" if error is None else f"error: {error}", flush=True)


if __name__ == "__main__":
    main()
