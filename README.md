# Nuffi Grain

Live granular effect with particle visuals, as a custom bitstream for the
[apf.audio Tiliqua](https://github.com/apfaudio/tiliqua) (hardware R5).

Version **1.0.0**.

Nuffi Grain records the signal on `in0` into a 5.4 second buffer and plays a
cloud of up to 8 short grains from it. Every grain is drawn as a particle on the
round video output. Three CV inputs with selectable targets, touch freeze, a
loop window timed with a touch stopwatch, seven grain envelopes and a
randomiser on a long encoder press are built in.

## Install

The release archive `nuffi-grain-v1.0.0-r5.tar.gz` goes into one of the
Tiliqua's 8 bitstream slots.

- Web flasher: open
  [apfaudio.github.io/tiliqua-webflash](https://apfaudio.github.io/tiliqua-webflash)
  in Chrome, choose the archive and a free slot.
- Command line, from the `gateware` folder of the Tiliqua repository:
  `pdm flash archive nuffi-grain-v1.0.0-r5.tar.gz --slot 7`

Then pick NUFFI-GRAIN in the bootloader menu.

## Manual

The full manual is in [docs/manual.md](docs/manual.md).

## Source code

Nuffi Grain is built inside the
[apfaudio/tiliqua](https://github.com/apfaudio/tiliqua) source tree, based on
upstream commit `c9efdf7`.

- `src/nuffigrain/`: gateware (`top.py`), Rust firmware (`fw/`), tests and assets.
- `src/tiliqua.patch`: the changes to upstream files (menu UI, option
  persistence, build alias).
- `src/LICENSE`: the upstream licence (CERN-OHL-S-2.0).

### Build

With the upstream toolchain set up, from this repository's root:

```sh
git clone https://github.com/apfaudio/tiliqua.git ../tiliqua
git -C ../tiliqua checkout c9efdf7
git -C ../tiliqua apply "$PWD/src/tiliqua.patch"
cp -r src/nuffigrain ../tiliqua/gateware/src/top/
cd ../tiliqua/gateware
git submodule update --init --recursive
pdm install
pdm nuffigrain build --name NUFFI-GRAIN
```

If a clock misses timing, rerun place-and-route with another nextpnr `--seed`.

### Tests

From the `gateware` folder (the tests are plain scripts, not pytest):

```sh
pdm run python src/top/nuffigrain/test/test_engine.py
pdm run python src/top/nuffigrain/test/test_blur.py
pdm run python src/top/nuffigrain/test/test_logo.py
```

The Rust grain scheduler has host tests: `rustc --test --edition 2021
src/top/nuffigrain/fw/src/grain.rs -o /tmp/grain_test && /tmp/grain_test`.
