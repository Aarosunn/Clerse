#!/usr/bin/env python3
"""A virtual pointer for a (headless) wlroots compositor, driven line by line on stdin.

    virtual-pointer.py WIDTH HEIGHT     (the output layout's size in logical px)

Commands, one per line; each is answered on stdout with `ok` once the compositor has handled it
(a wl_display.sync round trip: the events are on their way to the client, which may not have
drawn the result yet), or `error: ...`:
    move X Y      put the pointer at X Y (layout px, integers): one absolute motion
    down B / up B press / release button B: left, middle or right
    wheel DY      one vertical wheel step of DY px (signed integer; positive scrolls down)

Why a device of our own: a headless sway has no input devices, so its seat has no pointer and
clients never bind a wl_pointer. `swaymsg seat seat0 cursor set|press|release` is not enough
even once a device exists: `cursor set` warps without a motion event, so while a button is held
(sway's "down" state) the client gets no motion at all and a drag never moves (checked against
gpui's WAYLAND_DEBUG log: only wl_pointer.frame() between press and release). Events sent by a
zwlr_virtual_pointer_v1 go through the compositor's normal pointer path, drags included.

Python 3.10+ (`match`), standard library only: it speaks the Wayland wire format (u32 words in the host's byte order; a
message is object id, then size << 16 | opcode, then the arguments; strings are length-prefixed,
NUL-ended and padded to 4 bytes). Prints `ready` once the device exists. Exits 0 when stdin closes or the
compositor hangs up, 1 on a protocol error.
"""

import os
import select
import socket
import struct
import sys
import time

DISPLAY = 1  # wl_display is always object 1; the ids this client makes count up from 2
MANAGER = "zwlr_virtual_pointer_manager_v1"
# zwlr_virtual_pointer_v1 request opcodes (wlr-virtual-pointer-unstable-v1.xml)
MOTION_ABSOLUTE, BUTTON, AXIS, FRAME, AXIS_SOURCE = 1, 2, 3, 4, 5
# Linux input event codes (linux/input-event-codes.h)
BUTTONS = {"left": 0x110, "right": 0x111, "middle": 0x112}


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
            sys.exit(f"virtual-pointer: protocol error {code}: {message}")
        return obj, word & 0xFFFF, body

    def roundtrip(self, on_event=lambda *_: None):
        """wl_display.sync: returns once the compositor has handled everything sent before it,
        handing each event that arrives first to `on_event`."""
        callback = self.new_id()
        self.send(DISPLAY, 0, callback)
        while (e := self.event())[0] != callback:
            on_event(*e)


def create_pointer(c):
    registry = c.new_id()
    c.send(DISPLAY, 1, registry)  # wl_display.get_registry
    names = {}

    def on_global(obj, opcode, body):
        if obj == registry and opcode == 0:  # wl_registry.global(name, interface, version)
            (name,) = struct.unpack_from("=I", body)
            interface, _ = read_string(body, 4)
            names[interface] = name

    c.roundtrip(on_global)
    if MANAGER not in names:
        sys.exit(f"virtual-pointer: the compositor has no {MANAGER}")
    manager, pointer = c.new_id(), c.new_id()
    # wl_registry.bind(name, new_id): an untyped new_id carries interface and version before it.
    c.send(registry, 0, names[MANAGER], tail=string(MANAGER) + struct.pack("=II", 1, manager))
    c.send(manager, 0, 0, pointer)  # create_virtual_pointer(seat = null: the default seat, id)
    c.roundtrip()  # a refused bind or create arrives as wl_display.error before this returns
    return pointer


def run(c, pointer, width, height, line):
    """Send one command's events; the error text for a bad command, else None."""
    match line.split():
        case ["move", x, y] if is_int(x) and is_int(y):
            c.send(pointer, MOTION_ABSOLUTE, now_ms(), int(x), int(y), width, height)
        case ["down" | "up" as verb, button] if button in BUTTONS:
            c.send(pointer, BUTTON, now_ms(), BUTTONS[button], 1 if verb == "down" else 0)
        case ["wheel", dy] if dy.lstrip("-").isdigit():
            c.send(pointer, AXIS_SOURCE, 0)  # wheel
            # axis(time, vertical = 0, wl_fixed value): 24.8 fixed point, signed, sent as its u32 bits
            c.send(pointer, AXIS, now_ms(), 0, (int(dy) * 256) & 0xFFFFFFFF)
        case _:
            return f"bad command {line.strip()!r} (move X Y, down B, up B, wheel DY; B = left, middle, right)"
    c.send(pointer, FRAME)
    c.roundtrip()
    return None


def main():
    if len(sys.argv) != 3 or not all(is_int(a) for a in sys.argv[1:]):
        sys.exit("usage: virtual-pointer.py WIDTH HEIGHT")
    width, height = int(sys.argv[1]), int(sys.argv[2])
    c = Connection()
    pointer = create_pointer(c)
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
            error = run(c, pointer, width, height, line.decode())
            print("ok" if error is None else f"error: {error}", flush=True)


if __name__ == "__main__":
    main()
