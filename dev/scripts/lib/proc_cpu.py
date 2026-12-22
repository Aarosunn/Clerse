"""CPU time of a process, for the samplers (live-sampler.py, tools/observe.sh)."""
import os

CLK = os.sysconf("SC_CLK_TCK")  # ticks per second


def cpu_ticks(pid):
    """utime + stime of `pid`, or None when the process is gone."""
    try:
        with open(f"/proc/{pid}/stat") as f:
            rest = f.read().rsplit(")", 1)[1].split()
        return int(rest[11]) + int(rest[12])
    except (OSError, IndexError, ValueError):
        return None
