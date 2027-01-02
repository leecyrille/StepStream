#!/usr/bin/env python3
"""Puts the card image behind the card maker's own code, so that one file is all a person needs:

    pack-card-maker.py stepcraft-card.exe StepStream-pi4.img[.xz] VERSION "StepStream Card Maker.exe"

The format is in crates/stepcraft-card/src/package.rs. Windows runs a program with more behind it as before.
"""
import gzip
import hashlib
import json
import lzma
import shutil
import struct
import sys

FIRST_LINE = b"# StepStream settings for this card."
LENGTH = 4096  # build.sh fills stepstream.txt up to this


def main(program, image, version, out):
    opener = lzma.open if image.endswith(".xz") else open
    sha, size, at, before = hashlib.sha256(), 0, [], b""
    shutil.copy(program, out)
    with opener(image, "rb") as source, open(out, "r+b") as target:
        target.seek(0, 2)
        start = target.tell()
        with gzip.GzipFile(filename="", fileobj=target, mode="wb", compresslevel=1, mtime=0) as packed:
            while block := source.read(4 << 20):
                sha.update(block)
                # A file starts at a whole sector, so the line is never cut in two by a block's end.
                found = block.find(FIRST_LINE)
                while found >= 0:
                    if found % 512 == 0:
                        at.append(size + found)
                    found = block.find(FIRST_LINE, found + 1)
                size += len(block)
                packed.write(block)
        about = {"version": version, "size": size, "sha256": sha.hexdigest(), "packed": target.tell() - start}
        if len(at) != 1:
            sys.exit(f"stepstream.txt is in the image {len(at)} times")
        about.update(settings_at=at[0], settings_len=LENGTH)
        text = json.dumps(about).encode()
        target.write(text + struct.pack("<I", len(text)) + b"SSCARD01")
    print(about)


main(*sys.argv[1:])
