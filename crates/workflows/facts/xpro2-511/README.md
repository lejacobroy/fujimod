# X-Pro2 5.11: memory capture in service mode

Facts and a runner to read the X-Pro2's RAM through the service session
(`04cb:ff80`), so the facts a full `service-workflow.generated.json` still lacks
(configuration RAM view address, state words, callback table, output state; issue
321 lists the same gaps for the X-T2) can be located in a real dump.

The only camera write is one configuration **RAM** byte, `0xF7` (the debug gate),
and only if it reads 0. It is lost when the battery is removed. The reset guard
(`0xA3`), stored settings, flash, callbacks and the USB output state are never
touched, and no exit, reset or power command is sent. This is the
`service_capture` workflow, not Dev Tools' "Dump memory", which also arms the reset
guard and needs the facts this capture exists to find.

## Files

| File | Written by |
| --- | --- |
| `service-capture.inputs.json` | by hand: identity and entry the camera reports, the gate, the anchors, and where each came from (`basis`) |
| `service-capture.generated.json` | `scripts/locators/xpp_service_capture.py` |
| `service-capture-ranges.generated.json` | the same script: the memory the update itself lays out |

Regenerate (or `--check`) with the X-Pro2 5.11 update `FWUP0008.DAT`
(SHA-256 `6f9792e5…61dc54d`) and `fujimod-decompress`
(`cargo build --release -p fujimod-firmware`):

```sh
python3 scripts/locators/xpp_service_capture.py \
  crates/workflows/facts/xpro2-511/service-capture.inputs.json FWUP0008.DAT \
  crates/workflows/facts/xpro2-511 [--check]
```

## Build and run (macOS)

```sh
cargo build --release -p fujimod-workflows --features service-capture \
  --example service_capture_run
R=target/release/examples/service_capture_run
F=crates/workflows/facts/xpro2-511

# 1. Offline review: no device is opened. Prints the plan and the ranges.
$R $F/service-capture.generated.json $F/service-capture-ranges.generated.json /tmp/x --group runtime

# 2. Live. Camera in service mode (focus stick up + shutter fully pressed at
#    power-on), connected by USB, no other tool holding it.
$R $F/service-capture.generated.json $F/service-capture-ranges.generated.json \
  ~/xpro2-dump --group runtime --execute --allow-ram-gate-write
```

`--group runtime` reads the configuration mirror and the zero-filled data of every
loaded image (16.5 MB: where state words, slots and callback tables live). `--group
image` reads the loaded images themselves (23 MB), which the update already
contains: it is only worth it to see what the running camera changed. `--only
bss-5,configuration-mirror` picks ranges by name. Each range goes to `NAME.bin`;
`manifest.json` lists the address, size, SHA-256 and seconds of every finished one.
The first failure stops the run; nothing is retried.

**Afterwards, always:** remove the battery, disconnect USB, reinsert the battery.
Exit from service mode is only by battery removal.

## What is and is not established

Established from the update (the generator refuses if an anchor's instructions
differ): the configuration reader `0xb94684` loads the mirror pointer from
`0xea7eb8`; the mirror is `0x2668000`, `0x420000` bytes (the routine at `0xb94e0c` stores it and then clears that many bytes; the configuration capacity your camera reported in its log is the same); the
CMD dispatcher `0xadf3c8` refuses while configuration byte `0xF7` is 0 and calls
through the slots `0xe82144` and `0xe82140`. Every range lies inside an image,
its zero-filled data or the mirror, all memory the firmware owns after boot.

Corroborated in the emulator at REC (`xpro2` 5.11, 14 s guest): the two code
checks read back equal to the update; `[0xea7eb8] = 0x2668000`; the mirror holds
`0xAA55` at `0x202`, `02 45` at `0x204`, 0 at `0xF7`; every loaded image is in RAM
where the update puts it.

Not established:

- **Service entry.** The chord, `04cb:ff80`, the product and version strings and
  `0xF7 = 0` come from a physical X-Pro2 5.11. The emulator models no USB, so it
  cannot start a service session: holding the chord there boots to REC.
- **The 248-byte read size** is the other published setups' bound; 256 bytes work
  on the X-T2. Not measured on an X-Pro2.
- **That reads here are mapped on the camera.** The ranges are firmware-owned memory,
  and the code checks (the first reads) must pass before any range is read, but no
  unmapped-read behavior was measured. A read of an unmapped address hangs the
  session; remove the battery if that happens.
- The slots `0xe82144`/`0xe82140` are zero at REC in the emulator: something else
  (the console or USB initialization) fills them, which is what the dump should show.
