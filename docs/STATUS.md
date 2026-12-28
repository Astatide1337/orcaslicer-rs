# Status

Baseline: OrcaSlicer v2.5.5, `3c88cf76`. See [DECISIONS.md](DECISIONS.md).

## Units

| Unit | Crate | Owner | Reviewer | State |
|---|---|---|---|---|
| Clipper2 | `clipper2` | GPT-6.3 Astra | Claude | done; `oracle/clipper2/run.sh` agrees on 217,256 cases; about 1.4 times the C++ run time on large contours |
| Boost Voronoi | `voronoi` | GPT-6.3 Astra | Claude | done; `oracle/voronoi/run.sh` agrees on 100,000 cases; the repair code still needs a differential test |
| Option definitions, config, JSON/INI/G-code settings, command line | `config` | Claude | Astra | in review; `oracle/config/run.sh` agrees on 30,647 requests and all 15,641 shipped profiles |
| Config normalization, nozzle variants, validation, presets, placeholders | `config` | Claude | Astra | todo |
| Meshes, STL/OBJ, mesh slicing | `mesh` | GPT-6.3 Astra | Claude | in progress |

First end-to-end target: `tests/data/20mm_cube.obj` with the Creality Ender-3 0.4 profile gives the same G-code bytes as the official binary.

## Fuzzy skin reproducibility

On x86-64, two runs of the unmodified C++ fuzzy skin sampler on the first input from
`python3 oracle/perimeters/fuzzy.py 42 1` produced 47 and 48 polygon vertices.
`random_value()` seeds a thread-local MT19937 from the random device or a thread ID hash.
Arachne also schedules islands on TBB workers, so fixing the seed alone leaves worker assignment observable.
The fuzzy oracles seed the original sampler with 42 in a temporary translation unit.
The wall oracle limits TBB to one worker. Rust keeps one caller-provided MT19937 across the same input sequence.
Both compare the complete output without a tolerance.
