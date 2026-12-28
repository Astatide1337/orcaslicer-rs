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
