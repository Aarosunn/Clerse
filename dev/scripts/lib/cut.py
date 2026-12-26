#!/usr/bin/env python3
"""A socket between the app and the daemon that breaks at a chosen call (test/cut.sh).

  cut.py <work-dir>    listens on <work>/cut.sock, talks to <work>/clerse.sock

<work>/cut holds "<method> before" (the call never gets there) or "<method> after" (the daemon has it and nobody hears its
answer): at the next such call the connection closes, once, and the file goes. <work>/cut.log: every call, and the cuts.
"""
import json
import os
import socket
import sys
import threading
import time

from window_key import window_key

work = sys.argv[1]
order = f"{work}/cut"


def say(*words):
    with open(f"{work}/cut.log", "a") as f:
        print(*words, file=f)


def ordered(line):
    try:
        method, when = open(order).read().split()
    except (OSError, ValueError):
        return None
    if json.loads(line).get("method") != method:
        return None
    os.unlink(order)
    return when


class Link:
    def __init__(self, app):
        self.app, self.daemon, self.deaf = app, socket.socket(socket.AF_UNIX), False
        self.daemon.connect(f"{work}/clerse.sock")
        for way in (self.up, self.down):
            threading.Thread(target=way, daemon=True).start()

    def close(self):
        for s in (self.app, self.daemon):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def up(self):
        with self.app.makefile("rb") as calls:
            for line in calls:
                when = ordered(line)
                say(json.loads(line).get("method"), when or "")
                if when == "after":
                    self.deaf = True
                if when != "before":
                    self.daemon.sendall(line)
                if when == "after":
                    time.sleep(0.5)
                if when:
                    break
        self.close()

    def down(self):
        try:
            while part := self.daemon.recv(1 << 16):
                if not self.deaf:
                    self.app.sendall(part)
        except OSError:
            pass
        self.close()


if key := window_key(f"{work}/clerse.sock"):
    with open(os.open(f"{work}/cut.sock.key", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as copy:
        copy.write(key)
server = socket.socket(socket.AF_UNIX)
server.bind(f"{work}/cut.sock")
server.listen()
while True:
    Link(server.accept()[0])
