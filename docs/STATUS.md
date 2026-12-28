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
| Layers up to finished fills | `slicer` | Claude | `STEPS=1 oracle/print/run.sh`: walls, surfaces, shells, bridges, fills, ironing, simplification and overhangs of whole objects, starting from the model; 6,000 identical requests (seeds 9500–9507, 9600–9607, 9700–9707, 9800–9807, and 30200–30207 with short filament lists and many equal ironing regions) | no |
| Walls, fuzzy skin, bridges, interlocking | `perimeters` | GPT-6.3 Astra | `oracle/perimeters/*.sh`, `oracle/bridge/run.sh`; 18,000 wall cases in the recheck | yes |
| Polygon triangulation (GLU) | `geometry` | Claude | `oracle/geometry/tess.sh`: 48,000 polygons, half of them degenerate, and 2,021 capped cuts | no |
| G-code writer, reader, filters, time estimate | `gcode` | GPT-6.3 Astra | `oracle/gcode/run.sh`: 104,000 writer calls, 50,000 extruder states, 416 filter runs and 390 processor runs. Rechecked with new seeds and three other sliced files. Windows and plug-in post-processing and part of the processor's result are missing; forced ooze prevention with T1000 crashes the reference and is not compared | yes |
| Flat-bed brim | `brim` | GPT-6.3 Astra | `oracle/brim/run.sh`: 1,500 identical plates (seeds 994, 1721 and 58372). Includes automatic widths, ears, inner brims, multiple groups and instances, normal and tree supports. Belt brim is separate and unported | yes |
| Layer fills and ironing | `slicer`, `fill` | GPT-6.3 Astra | `oracle/layer_fill/run.sh 55555 580` matched 8,700 layers from reference-prepared surfaces at both scales, including all 29 sparse settings, 113 multi-region models, 119 models with multiple body boxes and both ironing patterns. Random rotation draws use a per-operation seed as described in DECISIONS.md. | yes |
| Seam placement | `seams` | GPT-6.3 Astra | `oracle/seams/run.sh` seeds 40726, 43794 and 48109 matched 28,500 requests across both rows. On CPU 6, seed 48109 took 16.61 s in Rust and 18.43 s in C++. Includes all five modes, painted walls, precise modifiers and warnings, ray sampling, mesh reduction, spline fitting, scarf decisions and staggered starts. First-layer support distance is undefined upstream (see DECISIONS). Dense production meshes, support layers and G-code export remain unverified. | pending |
| Perimeter travel | `seams` | GPT-6.3 Astra | The same runs matched 750 plates for wall extraction, boundary routing and retraction, plus 1,500 plates for internal and external travel, detour limits and wipe decisions. Includes holes, concavities, multiple objects and instances. | pending |
| Normal supports | `supports` | GPT-6.3 Astra | `oracle/supports/run.sh` matched 5,000 models on seeds 7753, 390247, 880193, 411 and 692387. Both public generators started from real slices and walls. Includes grid, snug, rafts, bridges, paint, multiple filaments, ironing, interface loops, plate tilt and bed exclusions. Belt prints, large-printer scaling and per-layer nozzle mapping remain unverified. | pending |
| Shared tree support geometry | `supports` | GPT-6.3 Astra | The same requests compare radii, heights, collision and avoidance areas, wall restrictions and placement on the model. The Rust cache fills whole columns. | pending |
| Tree support stages | `supports` | GPT-6.3 Astra | Set `TREE_GENERATION` for `oracle/supports/run.sh`. Seeds 72531, 11907 and 867530 matched 1,000/1,000 each for `overhangs`, `contacts`, `columns` and `branches` (including smoothing). Full layers matched for hybrid polygon columns with and without rafts (`hybrid_raft`, `hybrid`) and standalone rafts (`raft`, `tree_raft`). The 6,000 hybrid prints took 3.83 s in Rust and 5.56 s in C++. | pending |
| Tree support layers | `supports` | GPT-6.3 Astra | `full` matched 1,000/1,000 each on 72531 and 925337. Pinned to CPU 2, support generation on 72531 took 3.756 s in Rust vs 6.318 s in C++ for 600 conventional trees and 10.921 s vs 13.520 s for 400 organic trees. `general` matched 1,000/1,000 each on 11907 and 867530 including ironing. On 11907, `vertical_paths`, `vertical_organic` and `organic` matched 1,000/1,000 each. `organic_settings` matched 500/500 on 654391 with varied spacing, slow angle, top density and taper. | pending |
| Organic roofs | `supports` | GPT-6.3 Astra | `roof` matched 4,000/4,000 on 72531, 11907, 867530 and 501931 (1.732 s Rust, 3.363 s C++). Nine former failures first diverged at tip placement along thin strips at the bed exclusion margin. Replay also covers smoothing, slicing tapered meshes and projecting interfaces. | pending |
| Tree lightning and belt | `supports` | GPT-6.3 Astra | `lightning` matched 1,000/1,000 on 22871. `belt` matched 1,000/1,000 each on 22871 and 395221. These comparisons set the shear, axis and shift on sliced objects and check support layers. Printer transforms, a separate global object Z offset and belt G-code are unverified. | pending |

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
