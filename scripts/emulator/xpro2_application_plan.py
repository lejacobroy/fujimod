"""Build a loader-start application plan for the X-Pro2 5.11 emulator run.

Usage: python3 scripts/emulator/xpro2_application_plan.py FWUP0008.DAT OUTDIR

Writes, from the official update file:

- ``flash.bin``: the update bytes from offset 604 (0x25c), XOR 0xff, padded
  with 0xff to 64 MiB (the first 32 KiB match the catalog's flash control
  digest);
- ``loader.bin``: the 256 KiB stage-2 loader at NOR offset 0x20000 (update
  offset 131676), linked at address 0 with its reset vector at 0x100;
- ``stub.bin`` and ``plan.json``.

This follows ``gfx50r_application_plan.py``: the X-Pro2 update has the same
NOR offset and the same loader placement and vector table. Core 1 runs a short
delay loop at 0x800000 (``stub.bin``) and then jumps to the loader entry, so
that core 0 has cleared the loader's BSS before core 1 fills in the boot
handoff. The delay length is the GFX 50R's assumption, not measured on an
X-Pro2.

Then: ``fujimod-emulator boot --seconds 40 --screenshot lcd.png --camera
'{"body": "xpro2", "firmware": "5.11", "application_plan": "OUTDIR/plan.json",
"firmware_files": {"update": "FWUP0008.DAT"}}'``.
"""

import hashlib
import json
import struct
import sys
from pathlib import Path

UPDATE_SHA256 = "6f9792e53a776ee116732a6df4425b0f5393ad2f53655f573924afe9c61dc54d"
FLASH_OFFSET = 0x25C
FLASH_BYTES = 64 * 1024 * 1024
FLASH_CONTROL_BYTES = 32 * 1024
FLASH_CONTROL_SHA256 = (
    "c739fbeed409df7e4be6a217cb0097d4d2b994f6da478a762387870552f83248"
)
LOADER_NOR_OFFSET = 0x20000
LOADER_BYTES = 256 * 1024
LOADER_ENTRY = 0x100
STUB_ADDRESS = 0x800000
STUB_DELAY = 2_000_000
SVC_MODE_IRQ_FIQ_MASKED = 0xD3
# ldr pc, [pc, #0x18]: every exception vector loads its handler address.
VECTOR_LOAD = 0xE59FF018

# ldr r0, [pc, #8]; subs r0, r0, #1; bne -4; ldr pc, [pc]; .word delay; .word entry
STUB_WORDS = (0xE59F0008, 0xE2500001, 0x1AFFFFFD, 0xE59FF000, STUB_DELAY, LOADER_ENTRY)


def inverted(data: bytes) -> bytes:
    return bytes(byte ^ 0xFF for byte in data)


def build(update: bytes, out: Path) -> None:
    if hashlib.sha256(update).hexdigest() != UPDATE_SHA256:
        raise SystemExit("not the X-Pro2 5.11 FWUP0008.DAT")
    flash = inverted(update[FLASH_OFFSET:])
    if len(flash) > FLASH_BYTES:
        raise SystemExit("the NOR contents exceed 64 MiB")
    flash += b"\xff" * (FLASH_BYTES - len(flash))
    if hashlib.sha256(flash[:FLASH_CONTROL_BYTES]).hexdigest() != FLASH_CONTROL_SHA256:
        raise SystemExit(
            "the NOR contents do not match the catalog's flash control digest"
        )
    loader = flash[LOADER_NOR_OFFSET : LOADER_NOR_OFFSET + LOADER_BYTES]
    vectors = struct.unpack("<8I", loader[:32])
    reset = struct.unpack("<I", loader[32:36])[0]
    if any(word != VECTOR_LOAD for word in vectors) or reset != LOADER_ENTRY:
        raise SystemExit("no stage-2 loader vector table at NOR offset 0x20000")
    stub = struct.pack("<6I", *STUB_WORDS)
    out.mkdir(parents=True, exist_ok=True)
    (out / "flash.bin").write_bytes(flash)
    (out / "loader.bin").write_bytes(loader)
    (out / "stub.bin").write_bytes(stub)
    plan = {
        "configuration_id": "xpro2-511",
        "flash": "flash.bin",
        "images": [
            {
                "address": 0,
                "file": "loader.bin",
                "sha256": hashlib.sha256(loader).hexdigest(),
            },
            {
                "address": STUB_ADDRESS,
                "file": "stub.bin",
                "sha256": hashlib.sha256(stub).hexdigest(),
            },
        ],
        "board": {
            "kind": "xpp",
            "registers": [
                [["Pc", LOADER_ENTRY], ["Pstate", SVC_MODE_IRQ_FIQ_MASKED]],
                [["Pc", STUB_ADDRESS], ["Pstate", SVC_MODE_IRQ_FIQ_MASKED]],
            ],
        },
    }
    (out / "plan.json").write_text(json.dumps(plan, indent=1) + "\n")


def main(argv: list[str]) -> None:
    if len(argv) != 3:
        raise SystemExit(__doc__)
    build(Path(argv[1]).read_bytes(), Path(argv[2]))


if __name__ == "__main__":
    main(sys.argv)
