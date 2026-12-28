# Status

Baseline: OrcaSlicer v2.5.5, `3c88cf76`. See [DECISIONS.md](DECISIONS.md) for the rules and the known differences, and [inventory.tsv](../port/inventory.tsv) for the state of every upstream file.

The program cannot slice yet: the units below are the parts it will be made of.

## Units

"Rechecked" means that the other of the two authors ran the comparison with new random seeds.

| Unit | Crate | Author | Comparison with the C++ code | Rechecked |
|---|---|---|---|---|
| Clipper2 | `clipper2` | GPT-6.3 Astra | `oracle/clipper2/run.sh`: 217,256 cases; about 1.4 times the C++ run time on large contours | yes |
| Boost Voronoi | `voronoi` | GPT-6.3 Astra | `oracle/voronoi/run.sh`: 100,000 cases; the repair code still needs a differential test | yes |
| Options, files, command line | `config` | Claude | `oracle/config/run.sh`: 30,647 requests and all 15,641 shipped profiles | yes |
| Config rules, variants, validation | `config` | GPT-6.3 Astra | same script: 2,640 requests | yes |
| Macro language | `config` | both | `oracle/placeholder/run.sh`: 28,557 requests; regular expressions differ in rare cases, see section 7 of the decisions | yes |
| Geometry | `geometry` | GPT-6.3 Astra | `oracle/geometry/run.sh`: 10,583 cases | yes |
| ClipperUtils | `geometry` | Claude | `oracle/clip/run.sh`: 51,200 requests | yes |
| Path ordering | `geometry` | GPT-6.3 Astra | `oracle/chain/run.sh`: 22,003 cases | yes |
| Meshes, STL, OBJ, slicing, cutting | `mesh` | GPT-6.3 Astra | `oracle/mesh/run.sh` | yes |
| Medial axis, Arachne | `arachne` | GPT-6.3 Astra | `oracle/arachne/run.sh`: 100,000 cases | yes |
| Flow, extrusion entities | `toolpath` | GPT-6.3 Astra | `oracle/toolpath/run.sh`: 9,000 cases | yes |
| Infill patterns | `fill` | GPT-6.3 Astra | `oracle/fill/run.sh`: 117,000 cases; Arachne walls and arc fitting are not connected yet | yes |
| Elephant-foot compensation | `slices` | GPT-6.3 Astra | `oracle/elephant/run.sh 317` 5,003 identical cases | pending |
| Belt transforms and pre-slice lift | `slices` | GPT-6.3 Astra | `oracle/belt/run.sh 912` 5,032 bit-identical cases | pending |
| Multi-material and fuzzy skin painting | `slices` | GPT-6.3 Astra | `oracle/painting/run.sh 912` 1,214 identical cases on convex and concave prisms, plus 8 reduced Print regressions | pending |
| Boost.Regex recursive repeats | `regex` | GPT-6.3 Astra | `oracle/regex/run.sh 55555 {82001..82010}` 2,310,000 random and 18,423 recursive cases identical | pending |
| Layer heights | `slicer` | Claude | `oracle/slicing/run.sh`: 20,000 requests | no |
| Objects, regions, slicing into layers | `slicer` | Claude | `oracle/print/run.sh`: 16,800 identical requests including painted objects (seeds 3781–3788, 4901–4908 and 6811–6818, 700 each); interlocking, belts and re-using earlier results are missing | no |
| Flat-bed brim | `brim` | GPT-6.3 Astra | `oracle/brim/run.sh`: 1,500 identical plates (seeds 994, 1721 and 58372). Includes automatic widths, ears, inner brims, multiple groups and instances, normal and tree supports. Belt brim is separate and unported | pending |
| Normal supports | `supports` | GPT-6.3 Astra | `oracle/supports/run.sh` matched 5,000 models on seeds 7753, 390247, 880193, 411 and 692387. Both public generators started from real slices and walls. Includes grid, snug, rafts, bridges, paint, multiple filaments, ironing, interface loops, plate tilt and bed exclusions. Belt prints, large-printer scaling and per-layer nozzle mapping remain unverified. | pending |
| Shared tree support geometry | `supports` | GPT-6.3 Astra | The same requests compare radii, heights, collision and avoidance areas, wall restrictions and placement on the model. The Rust cache fills whole columns. Tree branch generation is a later unit. | pending |

Set `ORCA_SEED` to compare on other random inputs, or pass a seed to the scripts that take one.

First end-to-end target: `tests/data/20mm_cube.obj` with the Creality Ender-3 0.4 profile gives the same G-code bytes as the official binary.

## Fuzzy skin reproducibility

On x86-64, two runs of the unmodified C++ fuzzy skin sampler on the first input from
`python3 oracle/perimeters/fuzzy.py 42 1` produced 47 and 48 polygon vertices.
`random_value()` seeds a thread-local MT19937 from the random device or a thread ID hash.
Arachne also schedules islands on TBB workers, so fixing the seed alone leaves worker assignment observable.
The fuzzy oracles seed the original sampler with 42 in a temporary translation unit.
The wall oracle limits TBB to one worker. Rust keeps one caller-provided MT19937 across the same input sequence.
Both compare the complete output without a tolerance.
