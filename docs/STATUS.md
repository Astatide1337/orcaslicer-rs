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
| Elephant-foot compensation | `slices` | GPT-6.3 Astra | `oracle/elephant/run.sh 317` 5,003 identical cases | yes |
| Belt transforms and pre-slice lift | `slices` | GPT-6.3 Astra | `oracle/belt/run.sh 912` 5,032 bit-identical cases | yes |
| Multi-material and fuzzy skin painting | `slices` | GPT-6.3 Astra | `oracle/painting/run.sh 912` 1,214 identical cases on convex and concave prisms, plus 8 reduced Print regressions | yes |
| Boost.Regex recursive repeats | `regex` | GPT-6.3 Astra | `oracle/regex/run.sh 55555 {82001..82010}` 2,310,000 random and 18,423 recursive cases identical | yes |
| Layer heights | `slicer` | Claude | `oracle/slicing/run.sh`: 20,000 requests | no |
| Objects, regions, slicing into layers | `slicer` | Claude | `oracle/print/run.sh`: 16,800 identical requests including painted objects; 1 request in 2,400 crashes the reference (see the decisions). Belts and re-using earlier results are missing | no |
| Layers up to finished fills | `slicer` | Claude | `STEPS=1 oracle/print/run.sh`: walls, surfaces, shells, bridges, fills, ironing, simplification and overhangs of whole objects, starting from the model; 5,200 identical requests (seeds 9500–9507, 9600–9607, 9700–9707 and 9800–9807) | no |
| Walls, fuzzy skin, bridges, interlocking | `perimeters` | GPT-6.3 Astra | `oracle/perimeters/*.sh`, `oracle/bridge/run.sh`; 18,000 wall cases in the recheck | yes |
| Polygon triangulation (GLU) | `geometry` | Claude | `oracle/geometry/tess.sh`: 48,000 polygons, half of them degenerate, and 2,021 capped cuts | no |
| G-code writer, reader, filters, time estimate | `gcode` | GPT-6.3 Astra | `oracle/gcode/run.sh`: 104,000 writer calls, 50,000 extruder states, 416 filter runs and 390 processor runs. Rechecked with new seeds and three other sliced files. Windows and plug-in post-processing and part of the processor's result are missing; forced ooze prevention with T1000 crashes the reference and is not compared | yes |
| Flat-bed brim | `brim` | GPT-6.3 Astra | `oracle/brim/run.sh`: 1,500 identical plates (seeds 994, 1721 and 58372). Includes automatic widths, ears, inner brims, multiple groups and instances, normal and tree supports. Belt brim is separate and unported | yes |
| Layer fills and ironing | `slicer`, `fill` | GPT-6.3 Astra | `oracle/layer_fill/run.sh 55555 580` matched 8,700 layers from reference-prepared surfaces at both scales, including all 29 sparse settings, 113 multi-region models, 119 models with multiple body boxes and both ironing patterns. Random rotation draws use a per-operation seed as described in DECISIONS.md. | yes |
| Filament grouping and flush order | `toolorder` | GPT-6.3 Astra | `oracle/toolorder/run.sh` matched 2,000 cases (316 and 55555), including all six flow solvers, saved alternatives, AMS matching, clustering and layer sequences. Seed 55555 took 0.329 s in Rust and 8.278 s in C++ on one core including JSON. | no |
| Wipe tower (partial) | `wipetower` | GPT-6.3 Astra | `oracle/wipetower/run.sh` matched seeds 316 and 55555, each with 3,000 estimates, 273 Type2 primes, 65 Type2 plans with ramming, soluble tools, interface and gap walls, and 1,004 Type1 single-block plans with rectangle and rib walls, fillets, ironing and gaps. Seed 55555 took 1.286 s Rust and 2.312 s C++ including JSON. Single-head, dual-extruder and same-extruder nozzle change results matched. Type1 sparse, wrapping and timelapse modes matched. Multiple adhesion blocks, TPU reverse travel and Bambu arc fitting remain open. Belt coordinate transforms are outside these files. | no |
| Layer tool ordering (partial) | `slicer` | GPT-6.3 Astra | `oracle/toolordering/run.sh` matched 3,000 schedules, 100 Bambu dual-extruder schedules, 30 sliced cubes, 30 support schedules including belt bands and 60 per-copy wipe plans per seed (316 and 55555). Seed 55555 took 0.549 s Rust and 1.353 s C++ on one core. Manual and automatic dual-head maps, by-object scheduling, initial tools, single and dual-head change statistics, custom ticks, mixed splits, skirt and tower layers. Dynamic selector grouping, machine inventory integration and per-volume gradients remain open. | no |

Set `ORCA_SEED` to compare on other random inputs, or pass a seed to the scripts that take one.

First end-to-end target, not reached yet: `tests/data/20mm_cube.obj` with the Creality Ender-3 0.4 profile must give the same G-code bytes as the official binary.

## Fuzzy skin reproducibility

On x86-64, two runs of the unmodified C++ fuzzy skin sampler on the first input from
`python3 oracle/perimeters/fuzzy.py 42 1` produced 47 and 48 polygon vertices.
`random_value()` seeds a thread-local MT19937 from the random device or a thread ID hash.
Arachne also schedules islands on TBB workers, so fixing the seed alone leaves worker assignment observable.
The fuzzy oracles seed the original sampler with 42 in a temporary translation unit.
The wall oracle limits TBB to one worker. Rust keeps one caller-provided MT19937 across the same input sequence.
Whole objects use a new generator per layer, seeded with the seed plus the layer index, so that threads do not change the result.
Both compare the complete output without a tolerance.
