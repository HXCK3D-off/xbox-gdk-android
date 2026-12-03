#!/usr/bin/env python3
"""Refresh the "Current stop" section of docs/bringup-state.md from loader run logs.

    python3 scripts/android/bringup-state.py .scratch/run200.log
    python3 scripts/android/bringup-state.py .scratch/run200.log .scratch/run134.log \
        --write docs/bringup-state.md

The text between `<!-- current-stop:begin -->` and `<!-- current-stop:end -->`
is replaced; everything else in the document is left alone. Given more than one
log, the newest (by file mtime) wins for the stop, and each fact is labelled
with the log it came from, because the newest run usually does not arm every
switch.

Standard library only. Windows, Linux and macOS; python 3.8 or newer.

What it reads, all lines the loader (`Probe/loader.cpp`) prints:

    loader: guest stopped on signal 11 at address 0x0 after 93397 calls (host thread 11150)
    loader: staging slot 0: base 0x14688e110 size 0x7fffffff offset 0x44b2 flag 1
    loader: trap byte at 0x140003bf4 (behind the reported rip)
    loader: unwind from the fault, rip 0x140003bf5 rsp 0x6ded4d3680
    loader: tcp:7001 image base 0x140000000 entry 0x56a1ec8 size 0xb06d000 sections 10
    trace:       arg 0 is "memory:$000000014688E110,573936230656391364,574217722812956672:"

A log without a stop line, or a document without the markers, is an error
(exit 3 or 4) and nothing is written: an old stop beats a blank one.
"""

import argparse
import os
import re
import sys
import time

BEGIN = "<!-- current-stop:begin -->"
END = "<!-- current-stop:end -->"
DEFAULT_DOCUMENT = "docs/bringup-state.md"

STOP = re.compile(
    r"^loader: guest stopped on signal (?P<sig>\d+) at address (?P<addr>0x[0-9a-fA-F]+|\(nil\))"
    r" after (?P<calls>\d+) calls(?: \(host thread (?P<thread>\d+)\))?\s*$"
)
HOST_ABORT = re.compile(r"^loader: host abort \(signal (?P<sig>\d+)\) on thread (?P<thread>\d+)\s*$")
STAGING = re.compile(
    r"^loader: staging slot (?P<slot>\d+): base (?P<base>0x[0-9a-fA-F]+) size (?P<size>0x[0-9a-fA-F]+)"
    r" offset (?P<offset>0x[0-9a-fA-F]+) flag (?P<flag>\d+)\s*$"
)
TRAP = re.compile(r"^loader: trap byte at (?P<addr>0x[0-9a-fA-F]+)(?P<behind> \(behind the reported rip\))?\s*$")
UNWIND = re.compile(r"^loader: unwind from the fault, rip (?P<rip>0x[0-9a-fA-F]+) rsp (?P<rsp>0x[0-9a-fA-F]+)\s*$")
FRAME = re.compile(r"^\s+#(?P<n>\d+) rip (?P<rip>0x[0-9a-fA-F]+) rva (?P<rva>0x[0-9a-fA-F]+)\s*$")
IMAGE = re.compile(
    r"^loader: (?:tcp|files):\d+ image base (?P<base>0x[0-9a-fA-F]+) entry (?P<entry>0x[0-9a-fA-F]+)"
    r" size (?P<size>0x[0-9a-fA-F]+) sections (?P<sections>\d+)\s*$"
)
MEMORY = re.compile(r"memory:\$(?P<addr>[0-9a-fA-F]+),(?P<a>-?\d+),(?P<b>-?\d+):")
SSCANF = re.compile(r'hle: sscanf\("(?P<text>[^"]*)", "%p"\) -> (?P<fields>\d+)')
ATOI = re.compile(r"atoi\(0x[0-9a-fA-F]+, .*?\) = (?P<value>0x[0-9a-fA-F]+)")


class Log:
    """The facts one loader log carries. Every field is None until a line proves it."""

    def __init__(self, path):
        self.path = path
        self.name = os.path.basename(path)
        self.mtime = os.path.getmtime(path)
        self.stop = None
        self.abort = None
        self.staging = {}
        self.trap = None
        self.unwind = None
        self.image = None
        self.memory = None
        self.sscanf = None
        self.atoi_int_max = False
        self.lines = 0

    def when(self):
        return time.strftime("%Y-%m-%d %H:%M", time.localtime(self.mtime))


def read_log(path):
    log = Log(path)
    with open(path, "r", encoding="utf-8", errors="replace") as handle:
        chain = None
        for number, line in enumerate(handle, 1):
            log.lines = number
            line = line.rstrip("\n")
            if not line:
                continue

            match = STOP.match(line)
            if match:
                log.stop = {
                    "sig": int(match.group("sig")),
                    "addr": match.group("addr"),
                    "calls": int(match.group("calls")),
                    "thread": match.group("thread"),
                    "line": line,
                    "at": number,
                }
                continue

            match = HOST_ABORT.match(line)
            if match:
                log.abort = {
                    "sig": int(match.group("sig")),
                    "thread": match.group("thread"),
                    "line": line,
                    "at": number,
                }
                continue

            match = STAGING.match(line)
            if match:
                log.staging[int(match.group("slot"))] = {
                    "base": int(match.group("base"), 16),
                    "size": int(match.group("size"), 16),
                    "offset": int(match.group("offset"), 16),
                    "flag": int(match.group("flag")),
                    "line": line,
                    "at": number,
                }
                continue

            match = TRAP.match(line)
            if match:
                log.trap = {
                    "addr": int(match.group("addr"), 16),
                    "behind": bool(match.group("behind")),
                    "line": line,
                    "at": number,
                }
                continue

            match = UNWIND.match(line)
            if match:
                chain = {
                    "rip": int(match.group("rip"), 16),
                    "rsp": int(match.group("rsp"), 16),
                    "frames": [],
                    "line": line,
                    "at": number,
                }
                log.unwind = chain
                continue

            match = FRAME.match(line)
            if match and chain is not None:
                chain["frames"].append(
                    {
                        "n": int(match.group("n")),
                        "rip": int(match.group("rip"), 16),
                        "rva": int(match.group("rva"), 16),
                    }
                )
                continue
            if chain is not None and not line.startswith((" ", "\t")):
                chain = None

            match = IMAGE.match(line)
            if match:
                log.image = {
                    "base": int(match.group("base"), 16),
                    "size": int(match.group("size"), 16),
                    "sections": int(match.group("sections")),
                    "line": line,
                    "at": number,
                }
                continue

            match = MEMORY.search(line)
            if match:
                log.memory = {
                    "text": match.group(0),
                    "addr": int(match.group("addr"), 16),
                    "a": int(match.group("a")),
                    "b": int(match.group("b")),
                    "line": line.strip(),
                    "at": number,
                }
                continue

            match = SSCANF.search(line)
            if match:
                log.sscanf = {
                    "text": match.group("text"),
                    "fields": int(match.group("fields")),
                    "line": line.strip(),
                    "at": number,
                }
                continue

            match = ATOI.search(line)
            if match and int(match.group("value"), 16) == 0x7FFFFFFF:
                log.atoi_int_max = True
    return log


def hexof(value):
    return "0x%x" % value


def newest(logs, attribute):
    for log in sorted(logs, key=lambda item: item.mtime, reverse=True):
        if getattr(log, attribute):
            return log
    return None


def render(logs):
    logs = sorted(logs, key=lambda item: item.mtime)
    stop_log = newest(logs, "stop")
    if stop_log is None:
        raise ValueError("no 'loader: guest stopped ...' line in any log; nothing written")

    stop = stop_log.stop
    staging_log = newest(logs, "staging")
    trap_log = newest(logs, "trap")
    unwind_log = newest(logs, "unwind")
    image_log = newest(logs, "image")
    memory_log = newest(logs, "memory")

    out = [
        "*Generated by `scripts/android/bringup-state.py` from %s. Do not edit between the markers; regenerate.*"
        % ", ".join("`%s` (%s)" % (log.name, log.when()) for log in logs),
        "",
    ]

    address = "`0x0`" if stop["addr"] in ("0x0", "(nil)") else "`%s`" % stop["addr"]
    rip = "`%s`" % hexof(unwind_log.unwind["rip"]) if unwind_log else "unknown"
    if trap_log is not None:
        trap = "; trap byte `%s`%s. The trap byte means the title ran its own abort path, not a page fault." % (
            hexof(trap_log.trap["addr"]),
            " (behind the reported rip)" if trap_log.trap["behind"] else "",
        )
    else:
        trap = ". No `trap byte` line in the log."
    out.append("- **Guest address:** fault at %s; guest RIP %s%s" % (address, rip, trap))

    counts = sorted((log.mtime, log.stop["calls"]) for log in logs if log.stop)
    recent = [count for _, count in counts[-8:]]
    spread = ""
    if len(recent) >= 2:
        spread = " Across these logs: %s (range %d)." % (
            ", ".join(str(count) for count in recent),
            max(recent) - min(recent),
        )
    out.append("- **Guest calls:** `%d`.%s" % (stop["calls"], spread))
    out.append("- **The evidence line:** `%s` - from `%s`." % (stop["line"], stop_log.name))

    if staging_log is not None:
        slot = staging_log.staging.get(0)
        if slot is None:
            slot = staging_log.staging[min(staging_log.staging)]
        out.append("- **The record it died on:** `%s` - from `%s`." % (slot["line"], staging_log.name))
        if image_log is not None and image_log.image["base"] <= slot["base"] < image_log.image["base"] + image_log.image["size"]:
            out.append(
                "  - base `%s` is `%s` into the image (base `%s`, %d sections) - static image data, "
                "not a heap allocation" % (
                    hexof(slot["base"]),
                    hexof(slot["base"] - image_log.image["base"]),
                    hexof(image_log.image["base"]),
                    image_log.image["sections"],
                )
            )
        elif image_log is not None:
            out.append(
                "  - base `%s` is outside the image (base `%s`, size `%s`)"
                % (hexof(slot["base"]), hexof(image_log.image["base"]), hexof(image_log.image["size"]))
            )
        if slot["size"] == 0x7FFFFFFF:
            size_text = "size `0x7fffffff` is INT_MAX"
            if memory_log is not None and memory_log.memory["a"] > 0x7FFFFFFF:
                size_text += ', which is `atoi("%d")` on a 32-bit long' % memory_log.memory["a"]
            out.append("  - %s, not a buffer length" % size_text)
        else:
            out.append("  - size `%s` (%d bytes)" % (hexof(slot["size"]), slot["size"]))
        out.append(
            "  - flag `%d`%s"
            % (slot["flag"], " - owned, so the release treats the base as its own" if slot["flag"] == 1 else "")
        )
        if memory_log is not None:
            out.append("  - the title's text: `%s` - from `%s`" % (memory_log.memory["text"], memory_log.name))
            if memory_log.atoi_int_max:
                out.append("  - the traced `atoi` over its fields returns `0x7fffffff` - from `%s`" % memory_log.name)
        else:
            out.append("  - no `memory:$...` text in these logs")

    if unwind_log is not None and unwind_log.unwind["frames"]:
        out.append(
            "- **Unwind from the fault (rva):** %s - from `%s`."
            % (" <- ".join("`%s`" % hexof(frame["rva"]) for frame in unwind_log.unwind["frames"][:8]), unwind_log.name)
        )

    if stop_log.abort:
        out.append("- **Also in the log:** `%s`." % stop_log.abort["line"])

    return "\n".join(out) + "\n"


def splice(document, section):
    with open(document, "r", encoding="utf-8") as handle:
        text = handle.read()
    start = text.find(BEGIN)
    end = text.find(END)
    if start < 0 or end < 0 or end < start:
        raise ValueError("no `%s` ... `%s` markers in %s" % (BEGIN, END, document))
    updated = text[: start + len(BEGIN)] + "\n" + section + text[end:]
    with open(document, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(updated)


def main(argv):
    parser = argparse.ArgumentParser(
        description="Regenerate the current-stop section of docs/bringup-state.md from loader run logs."
    )
    parser.add_argument("logs", nargs="+", metavar="LOG", help="fexloader log; give several, the newest wins")
    parser.add_argument(
        "--write",
        nargs="?",
        const=DEFAULT_DOCUMENT,
        metavar="DOC",
        help="splice the section into DOC instead of printing it (default: %s)" % DEFAULT_DOCUMENT,
    )
    args = parser.parse_args(argv)

    logs = []
    for path in args.logs:
        if not os.path.isfile(path):
            print("no such log: %s" % path, file=sys.stderr)
            return 2
        logs.append(read_log(path))

    try:
        section = render(logs)
    except ValueError as error:
        print(str(error), file=sys.stderr)
        return 3

    if not args.write:
        sys.stdout.write(section)
        return 0

    try:
        splice(args.write, section)
    except (OSError, ValueError) as error:
        print(str(error), file=sys.stderr)
        return 4
    print(
        "wrote the current-stop section of %s from %s"
        % (args.write, ", ".join(log.name for log in sorted(logs, key=lambda item: item.mtime)))
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
