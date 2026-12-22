# X-Pro2 5.11: SD boot v1 with the stock firmware in the emulator

This note records how the stock X-Pro2 5.11 firmware starts from an SD boot v1
card in the emulator. It follows the X-T20 2.11 card start, which the progress
page grades for `sd-boot-v1-stock-boots-in-emulator`. The maintainers' pipeline
sets that grade. This note gives the evidence and what is still missing; it
does not claim the stage.

## The X-T20 precedent

- The X-T20 card start ran on the XPP graph board once the body declared the
  NOR identification byte and the SoC declared the memory port blocks (#111,
  commit `6f128981d`). The resident `ffboot.bin` runs its own stage 2, which
  reads the NOR identification (`0x9f`, Micron `0x20`) and writes those blocks.
- No boot ROM runs. Neither body has a catalog boot ROM (`boot_rom: null` on
  both progress pages); the start enters the card image at its entry, where the
  ROM's card load would hand over.
- The X-T20 body declares its SD boot chord (`boot.sd`: front command dial press
  and DELETE). A battery-pulled sweep on a real X-T20 found it (`d15675e4f`). A
  November regeneration of the progress pages (`0cf2359c5`) named "no `boot.sd`
  chord" as the missing fact for the X-T20 at that time.

The X-Pro2 already has the first two: `catalog/bodies/xpro2/body.json` declares
NOR identification `[32]`, and the memory port blocks belong to the shared XPP
SoC. The X-Pro2 recovery recipe is complete (`missing: []`, packaging
`ffsys.bin` + `ffboot.bin`, updater facts). Its `sd_boot_combination` is `null`
because `catalog/bodies/xpro2/controls.json` has no `boot.sd` chord.

## Card

```sh
fujimod-sd-card sd-boot-v1-startup xpro2-511 FWUP0008.DAT CARD
```

| File           | Size       | SHA-256                                                            |
| -------------- | ---------- | ------------------------------------------------------------------ |
| `ffsys.bin`    | 2,048      | `946ba2b364ed81d1e66eb7f19e3da8ef5d39038079ae1d0eba5910d47511198d` |
| `ffboot.bin`   | 40,235,008 | `0dd75e04f98e4684265dab935994e3e8c028e857f9031cfebe91db87d6feb289` |
| `FWUP0008.DAT` | 53,543,908 | the catalog update                                                 |

`ffboot.bin` is the resident RAM image: the loader at address 0, the preloaded
sections and the recipe's edits (preloaded section table, the cold reset mode
kept, the installed-flash signature probe skipped, Agate's preload helper).
The X-T20 2.11 card from `FWUP0013.DAT` has `ffboot.bin`
`938a1440...79a4bf8` (45,481,984 bytes) and the same `ffsys.bin` hash as its
recipe header.

## Start

An application startup plan stands in for the ROM's card load: `ffboot.bin` at
the packaging load address (0), both cores reset at the entry (0) in SVC mode
with interrupts masked (`Pstate` `0x1d3`), the installed firmware in the NOR
(the update's inverted contents from DAT offset `0x25c`, as the catalog start
uses), and the three card files on the card in slot 1 (`0xfff92000`). The
loader's reset path sorts the cores by MPIDR. The CLI takes such a plan as
`application_plan`:

```json
{
  "configuration_id": "xpro2-511",
  "flash": "nor.bin",
  "images": [{ "address": 0, "file": "CARD/ffboot.bin", "sha256": "0dd75e04..." }],
  "card_files": {
    "ffsys.bin": "CARD/ffsys.bin",
    "ffboot.bin": "CARD/ffboot.bin",
    "FWUP0008.DAT": "CARD/FWUP0008.DAT"
  },
  "board": {
    "kind": "xpp",
    "registers": [[["Pc", 0], ["Pstate", 467]], [["Pc", 0], ["Pstate", 467]]],
    "assets": { "xt20-211-statistics-window": "configurations/emulator/assets/xt20-211-statistics-window.bin" }
  }
}
```

```sh
fujimod-emulator boot --seconds 22 --output OUT \
  --camera '{"body":"xpro2","firmware":"5.11","firmware_files":{"update":"FWUP0008.DAT"},"application_plan":"plan.json"}' \
  --actions '[{"at_ms":5000,"press":{"control":"DISP_B","hold_ms":300}},{"at_ms":9000,"press":{"control":"DISP_B","hold_ms":300}}]'
```

The integration test
[`xpro2_sd_boot_v1.rs`](../../crates/fujimod-camera/tests/integration/xpro2_sd_boot_v1.rs)
builds the card with `fujimod-recovery`, writes this plan and runs the same
start. It needs `FUJIMOD_FIRMWARE_LIBRARY` with X-Pro2 5.11 and skips without
it. Here it passed in 68 s:

```sh
FUJIMOD_FIRMWARE_LIBRARY=LIBRARY cargo test --locked --release -p fujimod-camera \
  --test integration xpro2_sd_boot_v1
```

With the two presses removed it fails at the UI mode check (5, the START MENU,
instead of 3).

## Results (2026-12-21)

| Body, card                     | First frame (guest) | Without input | After DISP/BACK ×2 (5 s, 9 s)  |
| ------------------------------ | ------------------- | ------------- | ------------------------------ |
| X-T20 2.11, `FWUP0013.DAT`     | 2.37 s              | START MENU    | REC, live view, P mode         |
| X-Pro2 5.11, `FWUP0008.DAT`    | 2.21 s              | START MENU    | REC, live view, cards 1 and 2  |

The NOR holds no camera settings, so the stock first start asks for the
language, then shows "date and time cleared". DISP/BACK ("later") skips both.
At 14 s guest the X-Pro2 REC readiness words read UI mode 3 (REC), no pending
mode, no menu, and both identity checks (`0xb94708`+36, `0x1567678`+180) hold.
The X-T20 card reads the same with its own record. A 22 s X-Pro2 run took
77 s of wall time on a loaded host.

The run report's `shooting_screen` stays empty because the system mode reads 6,
not the record's 1. The stock catalog start of the X-Pro2 without settings,
with the same two presses, also reads 6, as does the X-T20 card start. The 6
comes from skipping the first start, not from the card.

### Settings are not carried into a card start

The stock catalog start installs settings in the NOR journal and writes the
16-byte profile header into the synthesized loader handoff (`+0x148`) and the
sub-CPU registers `0x50`..`0x5f`. In the card start the card's own loader builds
the handoff at `0x1ac28` (its first words are the GPIO input levels) and leaves
`+0x148` zero. The 5.11 settings-header reader takes the handoff copy on its
first read, so a trial that placed the profile in the NOR journal and the
sub-CPU registers still showed START MENU. That trial was not kept. Where a
real camera's loader gets the header is not established.

## On a real camera (2026-12-22)

The card above, without `FWUP0008.DAT`, was tried on a real X-Pro2 5.11
(boot ROM SHA-256 `632445…`, the X-T2 4.41 ROM). The card was 32 GB or
smaller and formatted in the camera; it was in slot 1. Before each try, the
power switch was OFF, the battery was removed and reinserted, and the USB
cable was unplugged. The buttons were held while the switch was turned on.

| Card in slot 1           | Held at power-on                      | Result                                                                                     |
| ------------------------ | ------------------------------------- | ------------------------------------------------------------------------------------------ |
| `ffsys.bin`+`ffboot.bin` | rear dial press + Fn (top)            | Black for about 15 s, card lamp off, then the shooting screen with a white parallelogram   |
| none                     | rear dial press + Fn (top)            | Normal start                                                                               |
| `ffsys.bin` only         | rear dial press + Fn (top)            | Stays black; the battery was removed                                                       |
| `ffsys.bin`+`ffboot.bin` | rear dial press + DRIVE/Delete, VIEW MODE, AE-L, AF-L, Q, PLAY, front dial press | Normal start                                                     |
| `ffsys.bin`+`ffboot.bin` | DISP/BACK                             | FIRMWARE UPGRADE screen (`boot.firmware_update`); the battery was removed                 |

The ROM takes the card path only with rear dial press + Fn. With `ffsys.bin`
alone it never returns to the installed firmware. With both files it waits
about as long as reading the 40 MB `ffboot.bin` takes, and the camera then
runs. So the running firmware is the card image, not a fallback to flash. A
first sweep with the USB cable plugged in started normally with every chord,
including this one: `usb: false` matters.

The catalog wires the two buttons to the pins the X-T2 uses: the rear dial
press is `controls-gpio-0-13` and the top Fn button (`movie_record_button`,
key `FUNCTION`) is `controls-gpio-0-14`, the X-T2 `fn1_button` and X-T20
`delete_button` pin. The chord for `catalog/bodies/xpro2/controls.json`
would be:

```json
"sd": {
  "usb": false,
  "hold": [{ "id": "rear_command_dial.press" }, { "id": "movie_record_button" }]
}
```

It is not added here: `recipes_match_catalog_identities_and_generation`
requires `catalog/recovery/recipes.generated.json` to carry the same chord,
and that file's generator is not in the repository.

The camera reached the shooting screen without the first-start screens the
emulator shows, so on hardware the card start does receive the settings
header. After the card starts, the owner's settings, date and time were
unchanged on the next normal start. The white parallelogram is not explained
yet.

## What remains

- **`boot.sd` chord.** Found on hardware (above): rear dial press + Fn, USB
  unplugged, slot 1. It still needs declaring in `controls.json` together with a
  regenerated recovery recipe.
- **Boot ROM.** The emulator start skips the ROM, as the X-T20's does. It shows
  the card image runs to REC; the camera result above shows the X-Pro2 ROM
  loading it.
  `bindings/python/tests/test_xpp_rom_sd.py` runs a GFX 50R (Agate) ROM read
  through a card load. Using such a borrowed ROM for the X-Pro2 would be a
  reference model only. The repository's rule is not to mistake a reference
  ROM for X-Pro2 qualification (NEXT-STEPS), and the per-body ROM fields stay
  unqualified.
- **REC with settings** needs the loader handoff's header source (above).

## Local evidence

Screenshots and plans stay with the owner, outside Git: `runs/sd-boot-v1/` in
the local firmware workspace (`xpro2-511-card-start-menu.png`,
`xpro2-511-card-date-cleared.png`, `xpro2-511-card-rec.png`,
`xt20-211-card-start-menu.png`, `xt20-211-card-rec.png`, both plans and the
plan writer `make_plan.py`).
