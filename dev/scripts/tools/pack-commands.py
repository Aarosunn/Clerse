#!/usr/bin/env python3
"""Packs an extract of Fig's command list into the file the app reads.

  python3 -I dev/scripts/tools/pack-commands.py <extract.json>

The extract holds, per command, "d" (its line), "o" (its flags), "s" (its subcommands) and "same"
(it has the flags and subcommands of this sibling). A command that `own.txt` describes is left out.
Its texts are cut at 160 letters. Of a cut one only the first sentence stays, and none that tells what
happens without the flag: "Usually, the command refuses ..." is what is left of `git push --force`.
The result: a line "name bytes" per command, an empty line, then per command a deflated block, written like `own.txt`.
"""
import json, pathlib, re, sys, zlib

UI = pathlib.Path(__file__).resolve().parents[3] / "crates" / "clerse-ui"
OWN = UI / "model" / "src" / "derive" / "command_words" / "own.txt"
OUT = UI / "theme" / "assets" / "commands.bin"
SHELL_SYNTAX = {"-", "do", "elif", "else", "for", "if", "then", "until", "while"}
NOT_TEXT = re.compile("[^\u0020-\u024f\u2010-\u2027\u2030-\u205e]")
CUT_AT = 145
UNFINISHED = re.compile(r" (?:i|a|an|and|the|or|with)$")
SPEAKS_OF_THE_USUAL_CASE = re.compile(r"(?:By default|Normally|Usually|In|Instead|If|When|Without)\b")


def line(text):
    text = " ".join(NOT_TEXT.sub(" ", text).split())
    if (len(text) >= CUT_AT and text[-1] not in ".)`") or UNFINISHED.search(text):
        first, ends, _ = text.partition(". ")
        text = first if ends and not SPEAKS_OF_THE_USUAL_CASE.match(first) else ""
    return text.removesuffix(".")


def flags(node):
    by_text = {}
    for name, text in node.get("o", {}).items():
        name = name.split("=")[0].removesuffix("...")
        if name.startswith("-") and name.strip("-") and " " not in name and line(text):
            by_text.setdefault(line(text), []).append(name)
    return by_text.items()


def write(name, node, siblings, depth, out):
    same = node.get("same")
    while same and "same" in siblings[same]:
        same = siblings[same]["same"]
    if depth == 0 and same:
        node, same = {**siblings[same], "d": node["d"]}, None
    out.append(" " * depth + name + (f" >{same}" if same else "") + ": " + line(node.get("d", "")))
    for text, names in flags(node):
        out.append(" " * (depth + 1) + " ".join(dict.fromkeys(names)) + ": " + text)
    subs = node.get("s", {})
    for sub, below in subs.items():
        if " " not in sub:
            write(sub, below, subs, depth + 1, out)


def main():
    commands = json.loads(pathlib.Path(sys.argv[1]).read_text())["commands"]
    heads = [head.split(": ")[0] for head in OWN.read_text().splitlines() if head[0] not in " +"]
    own = {name for head in heads for name in head.split()}
    index, blocks = [], []
    for name in sorted(commands.keys() - own - SHELL_SYNTAX):
        out = []
        write(name, commands[name], commands, 0, out)
        packer = zlib.compressobj(9, zlib.DEFLATED, -15, 9)
        blocks.append(packer.compress("\n".join(out).encode() + b"\n") + packer.flush())
        index.append(f"{name} {len(blocks[-1])}\n")
    OUT.write_bytes("".join(index).encode() + b"\n" + b"".join(blocks))
    print(f"{len(blocks)} commands, {OUT.stat().st_size} bytes")


main()
