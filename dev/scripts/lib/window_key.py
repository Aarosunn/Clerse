"""The key that opens the window's socket (docs/spec/PROTOCOL.md, "The key"), read as clerse-protocol's `read_key` does.

  window_key.py <socket>    prints it as JSON

None for a daemon from before the keys, which has no such file.
"""
import json
import os
import stat
import sys

MAX_KEY = 1024


def window_key(sock) -> str | None:
    path = f"{sock}.key"
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)
    except FileNotFoundError:
        return None
    with open(fd) as file:
        there = os.fstat(fd)
        if not stat.S_ISREG(there.st_mode):
            raise OSError(f"{path} is not a file")
        if there.st_uid != os.geteuid():
            raise OSError(f"{path} belongs to another user")
        key = file.read(MAX_KEY + 1)
    if len(key) > MAX_KEY:
        raise OSError(f"{path} is too long for a key")
    return key


if __name__ == "__main__":
    print(json.dumps(window_key(sys.argv[1])))
