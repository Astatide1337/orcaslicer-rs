<img src="assets/icon.svg" width="64" height="64" alt="">

# orcaslicer-rs

A native Rust rewrite of [OrcaSlicer](https://github.com/OrcaSlicer/OrcaSlicer) that aims to keep every observable behaviour of one fixed upstream release, v2.5.5.

**This is unfinished. It cannot replace OrcaSlicer yet.** [docs/STATUS.md](docs/STATUS.md) says what works and how that was checked. [port/inventory.tsv](port/inventory.tsv) lists every upstream source file and its state.

## Build and test

```sh
cargo build --release
cargo test --workspace --release      # needs no upstream code
scripts/reference.sh fetch            # pinned upstream source and official binary
oracle/print/run.sh                   # each oracle/*/run.sh compares one unit with upstream
```

## Contribute

See [CONTRIBUTING.md](CONTRIBUTING.md). It explains the setup and has a prompt with which a coding agent can start on one piece.

## Licence

AGPL-3.0, as OrcaSlicer. This is a derivative work of OrcaSlicer and of the projects it builds on: PrusaSlicer, Slic3r, Bambu Studio, SuperSlicer and CuraEngine. Ported third-party libraries keep their own notices in [NOTICE.md](NOTICE.md).
