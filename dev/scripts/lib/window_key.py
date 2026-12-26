"""The key that opens the window's socket (docs/spec/PROTOCOL.md, "The key"), read as clerse-protocol's `read_key` does."""
import os
import stat


def window_key(sock) -> str:
    path = f"{sock}.key"
    with open(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC)) as key:
        if not stat.S_ISREG(os.fstat(key.fileno()).st_mode):
            raise OSError(f"{path} is not a file")
        return key.read(1024)
