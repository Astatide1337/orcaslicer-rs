# Status

Baseline: OrcaSlicer v2.5.5, `3c88cf76`. See [DECISIONS.md](DECISIONS.md).

## Units

| Unit | Crate | Owner | Reviewer | State |
|---|---|---|---|---|
| Clipper2 | `clipper2` | GPT-6.3 Astra | Claude | in progress |
| Boost Voronoi | `voronoi` | GPT-6.3 Astra | Claude | in progress |
| Option definitions, config, JSON profiles | `config` | Claude | Astra | in progress |
| Meshes, STL/OBJ, mesh slicing | `mesh` | GPT-6.3 Astra | Claude | in progress |

First end-to-end target: `tests/data/20mm_cube.obj` with the Creality Ender-3 0.4 profile gives the same G-code bytes as the official binary.
