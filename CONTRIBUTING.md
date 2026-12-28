# Contributing

This project rewrites OrcaSlicer v2.5.5 in Rust, piece by piece, and proves each piece against the original program. Most of the work is done by coding agents such as Claude Opus 5.6 that a person starts and supervises. You need to know neither the whole code base nor slicing to help: pick one piece, give your agent the prompt below, and ship it. Contributors are invited and trusted: you merge your own pull requests, and nobody has to approve them.

## 1. Set up

You need Linux on x86-64 with `git`, `curl`, Python 3, a C compiler and [rustup](https://rustup.rs), which reads the Rust version from `rust-toolchain.toml`. Allow about 2 GB for the original program and its source.

```sh
cargo test --workspace --release          # works without the original
scripts/reference.sh fetch                # pinned source and official program, into ~/.local/share/orcaslicer-rs
cargo build --release --bins --examples
ln -sfn ~/.local/share/orcaslicer-rs/release/squashfs-root/resources target/resources
```

Check that both programs run and agree:

```sh
python3 oracle/export/corpus.py 1 10 4    # slices 10 random cases with the official program: SEED COUNT JOBS
python3 oracle/export/compare.py s1_ 4    # compares the G-code of the engine
python3 oracle/cli/slice.py s1_ 4         # compares the command line program, with its errors
```

The scripts named `oracle/*/run.sh` compare single functions with the C++ code. They also need Docker, the program `docker`, and `scripts/reference.sh build`, which takes over an hour and about 11 GB. Many pieces can do without them.

## 2. Pick a piece

[docs/STATUS.md](docs/STATUS.md) says what works and lists the known gaps. [port/inventory.tsv](port/inventory.tsv) has every original source file with its state (`todo`, `partial`, `ported`, `verified`). Open areas, roughly from small to large:

| Area | Original code |
|---|---|
| Command line options that are refused so far (see "Command line" in STATUS.md) | `src/OrcaSlicer.cpp` |
| Other model formats, such as STEP and OBJ with colours | `src/libslic3r/Format` |
| Remaining printer features, such as independent dual extruders (IMEX) and bed exclusion volumes | `src/libslic3r` |
| Resin printing | `src/libslic3r/SLA`, `SLAPrint*.cpp` |
| Calibration prints | `src/libslic3r/calib.cpp`, `src/slic3r/Utils` |
| G-code preview | `src/libvgcode` |
| Network, printer connections and plug-ins | `src/slic3r/Utils`, `src/slic3r/plugin` |
| User interface: windows, 3D view, tools, shortcuts, translations | `src/slic3r/GUI` |
| Windows and macOS | all of it |

Look at the open pull requests first, so that two people do not port the same thing. Then open a **draft pull request** that names your piece, before you write much code, so that others see it is taken. Keep it to one piece that you can finish and compare. If you are the first in a large area, such as the user interface, choose the design and the crates yourself and write them down in docs/DECISIONS.md, so that the next person builds on them.

## 3. Start your agent

Clone the repository, start the agent in it, and paste this. Replace the line in capitals.

```text
You are helping with a complete, native Rust rewrite of OrcaSlicer. The repository you are in holds what exists.
Your piece: WHAT YOU PICKED, FOR EXAMPLE "the command line option --skip-objects".

First read CONTRIBUTING.md, docs/STATUS.md and docs/DECISIONS.md, then the original code for your piece and the
Rust crates it touches. Check the open pull requests so that you do not repeat somebody's work.

What we are building
- The same product in another language. It is not a new, smaller or redesigned slicer, and not a Rust shell around
  the C++ code. Users must get the same behaviour: slicing, toolpaths, G-code, settings and defaults, profiles,
  project files, calibration, user interface, shortcuts, command line, integrations and translations.
- The reference is OrcaSlicer v2.5.5, commit 3c88cf761ea11187b6b7fb48b2e0dd85ddf8a49a, and never moves. Its source is
  in ~/.local/share/orcaslicer-rs/reference and the official program beside it. Treat both as read-only.
- Files must work both ways between the two programs.

How to work
- Own the whole piece. Read the original, port it, compare it, fix it, document it. Decide routine questions yourself
  and write down the decisions that matter. Keep going until the piece is done or you can show what blocks it.
- Port what the C++ code does, not what it seems to mean. The order of ties, the order of iteration, the rounding and
  the order of floating point operations all show up in the G-code. Name the original file in the Rust code.
- Compare early. Run both programs on the same input, then on many random inputs with new seeds. The expected result
  is always produced by the original program, never written by hand or by the port.
- Every difference is a defect until you can explain it. Find the first place where the two differ and go back to the
  cause. Do not add tolerances. If the original gives different results by itself, prove it with repeated runs first.
- Turn each fixed difference into a small stored regression case.
- Never weaken a test, skip a case or change an expected result to make something pass.
- Undefined behaviour, crashes and security holes of the original need not be copied. Do something safe instead and
  add it to section 6 of docs/DECISIONS.md.
- Write idiomatic, safe Rust. No calls into the original engine and no bindings to it. `unsafe` is denied.
- It should be at least as fast as the original. Measure before you claim so.
- Keep the licences and notices of code you port, in NOTICE.md where needed.
- If something is missing, refuse it with a clear error. Never let it silently give another result.

Safety
- Do not control real printers, sign in to accounts, publish releases or overwrite the user's files.
- Never start the official program without an action such as --slice, because it then opens its window.
- Use the scripts in oracle/, which hide the display, use a separate home directory and limit the memory.

Before you hand over
- Run: cargo fmt --all --check
       cargo clippy --workspace --all-targets -- -D warnings
       cargo test --workspace --release
- Repeat the comparisons of the older pieces that your change can affect.
- Have the change reviewed by a second agent or model with a fresh context. Give it the diff and the C++ code, and ask
  for differences that a user would notice. Check each finding against the original before you accept or reject it.
- Update docs/STATUS.md and port/inventory.tsv: what works, how you compared it (command, seeds, counts) and what is
  still missing. Mark a file "verified" only if all of its behaviour was compared.
- Open or update one pull request for this piece only. When the check job passes, the comparisons match and the
  review findings are settled, merge it yourself, delete the branch and take the next piece in the same area.

Proof is required. Put into the pull request: the tested commit, every command with its seeds and the last line of its
output, the comparison with the original through the way a user reaches the feature, and what was not compared. Run
them again after your last change. Without this proof, do not merge.

Be honest. Never claim a test you did not run, and say plainly what differs or is untested. Many passing cases are
evidence, not proof that both programs are always equal. Do not call the rewrite complete.

Begin now.
```

## 4. The pull request

Say what now works, which commands you ran with which seeds, how many cases matched, and what is still open. A good result line looks like this:

> `slice.py s86`: 190 of 190 identical, including 74 error results.

**No proof, no merge.** Every pull request must show, in its description:

- the commit that was tested, and that it is the last one of the branch;
- each command as it was run, with its seed and count, and the last line it printed;
- the comparison with the *original program or its C++ code* through the way a user reaches the feature. The port's own tests alone prove nothing about equality;
- for something without a comparable file, such as a window, pictures of both programs in the same state and the steps to get there;
- what was not compared.

"It should work", "the tests pass" without output, or results from an earlier commit are not proof. Somebody else must be able to repeat every command and get the same result.

Merge it yourself when this proof is there and:

- the `check` job passes;
- the comparisons for your piece match, or each remaining difference is explained;
- STATUS.md and the inventory are up to date;
- stored cases are small, a few hundred KB at most each.

`main` must always build and pass. If something you merged breaks an older comparison, fix or revert it first.

## Useful to know

- `oracle/export/shrink.py CASE` drops settings from a failing case for as long as it still fails.
- The first differing line is rarely where the mistake is, but usually close to it. Values inside the original can be printed with templates, for example `--layer-change-gcode=';X {layer_num}'`.
- The original sometimes dies with `free(): invalid pointer` when many run at once. Repeat that case alone.
- The last digits depend on the version of the C library. Run both programs on the same system.
- By contributing you agree that your work is under the [AGPL-3.0](LICENSE), like OrcaSlicer.
