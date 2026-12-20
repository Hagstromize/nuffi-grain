# Nuffi Grain Manual

Live granular effect with particle visuals as a bitstream for the apf.audio Tiliqua

Platform: apf.audio Tiliqua (hardware R5), bitstream

## Manual

The full manual is in [docs/manual.md](docs/manual.md). It is generated from
the Claude Doc "Nuffi Grain Manual" and is compiled together with the other modules into
the Kindle handbook
([Hagstromize/kindle-handbuch](https://github.com/Hagstromize/kindle-handbuch)).

## Source code

Version v0.13.1. Nuffi Grain is built inside the
[apfaudio/tiliqua](https://github.com/apfaudio/tiliqua) source tree, based on
upstream commit `c9efdf7`.

- `src/grainswarm/`: gateware (`top.py`), Rust firmware (`fw/`), tests and assets.
  The internal folder and build alias keep the old name `grainswarm`.
- `src/tiliqua.patch`: the changes to upstream files (menu UI, option persistence,
  build alias).
- `src/LICENSE`: the upstream licence (CERN-OHL-S-2.0).

### Build

With the upstream toolchain set up, from this repository's root:

```sh
git clone https://github.com/apfaudio/tiliqua.git ../tiliqua
git -C ../tiliqua checkout c9efdf7
git -C ../tiliqua apply "$PWD/src/tiliqua.patch"
cp -r src/grainswarm ../tiliqua/gateware/src/top/
cd ../tiliqua/gateware
git submodule update --init --recursive
pdm install
pdm grainswarm build --name NUFFI-GRAIN
```

If a clock misses timing, rerun place-and-route with another nextpnr `--seed`.
