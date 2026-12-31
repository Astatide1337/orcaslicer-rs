# Status

Baseline: OrcaSlicer v2.5.5, `3c88cf76`. See [DECISIONS.md](DECISIONS.md) for the rules and the known differences, and [inventory.tsv](../port/inventory.tsv) for the state of every upstream file.

The engine slices an OBJ file to the same G-code bytes as the official program for the printers and settings listed under "Whole slices". The command line program slices STL and OBJ files with preset files, checks the settings, and writes the same reports and exit codes; see "Command line". Without an action the binary opens the native desktop interface. Prepare supports mesh import, plate and object editing, camera views, arrangement and orientation. Move plate to the front keeps per-plate instructions and tower positions together through Undo and Redo. Switching plates reloads completed previews. Re-slicing one plate keeps other results from the same project revision. Ctrl+G exports the selected plate as a sliced 3MF, except for calibration jobs which currently produce raw G-code only. Sliced archives omit the original meshes and run configured G-code plugins per exported plate. Export G-code writes the raw toolpaths. Export all plate sliced file needs a single completed Slice all run. Finished results survive an edit that does not touch their plate. Rebuilding a combined archive from separate jobs remains open. The sidebar loads vendor profiles, embedded project presets and STL/SVG bed artwork. Setup Wizard installs release profile caches in the data directory (`--datadir` or XDG config home under OrcaSlicer). It restores local selections and physical printer names. Preset editing, save as, delete, material colours and flushing volumes use `presets`. Opening uses KDialog or Zenity on Linux. Select a printer before slicing. Slice plate and Slice all report nine milestones for CLI jobs, support cancellation and display warnings. Calibration runs in process and checks cancellation between stages. Desktop Preview reports conflicting paths as a serious warning with both object names, layer and Z. The standalone CLI rejects them by default. Save updates the open project. Save As and exports (G-code, sliced 3MF, STL and config) use native dialogs. Mixed drops open the first 3MF by filename and import further projects and meshes as geometry. Undo and Redo track the saved history state. Restoring global fields to their saved values clears the save prompt. Preset switches and bed resizing also compare the resulting settings, including tower positions. Filament remapping can change model assignments and still counts as an edit. Use ORCA_GUI_MIXED_DROP=1 or ORCA_GUI_UNDO_SAVE=1 with the GUI flow to check these paths. Run `ORCA_MEMORY=4G python3 oracle/gui/flow.py /tmp/orca-screens` with the release resources for a software-rendered A1 slice and export comparison. Settings support Ctrl+F, three visibility modes, typed vector and G-code editors, reset and object/part overrides. Run `python3 oracle/gui/toggles.py` after the release build to compare 4,096 configurations with compiled FFF and printer/filament functions (514 distinct outputs, one variant per input). The test substitutes device flags and dialog answers. It does not prove wx layout, repeated dialog state or the filament override subpage. Preview shares the Prepare camera and bed, with canvas sliders, a floating legend, belt views, saved preferences and the layer slider's menus for pauses, custom G-code, filament changes and jumping to a layer. As in the original, a layer command keeps the old toolpaths until the plate is sliced again. Set `ORCA_GUI_ARCHIVE=1` on the GUI flow for plate thumbnails, combined statistics and dark mode. On Linux and macOS the window follows the desktop's light or dark theme when it starts, as in the original; Windows has the preference. Calibration in the Prepare menu supports printers with several nozzles and distributes batches of PA patterns across plates. Seven stored C++ G-code files match through desktop setup, slice and Preview (`cargo test --release -p orca-gui dialog_to_preview_matches_cpp`). Physical Printer saves local presets. Send and the upload queue use native hosts. Device opens the native Bambu LAN and Moonraker monitors or a configured web address. See the Device sections for protocol and verification coverage. Run `python3 oracle/gui/tables.py` to compare shortcut and tab declarations and the C++ camera zoom cases, then `cargo test -p orca-gui --release` for headless editing.

Startup restores compatible presets and adds the printer model's default materials when its installed filaments are incompatible. Tool changers restore saved nozzle volumes, AMS counts, filament colours and flush tables. The first plate estimates the prime tower before the bed is applied, then places it on the known bed when it becomes visible. Printer changes and new projects recalculate the default. Compare the desktop slices with `oracle/gui/twins.py`.

A failed CLI G-code or 3MF export can leave the previous file in place. Check the exit code before using it. The CLI supports automatic unit conversion and all three ground-face switches. `--repair` and Fix Model share shell cleanup, winding correction, hole filling, and painting transfer. Closed shells use intersection and containment checks. Border welding retries at 10 and 100 times the initial radius while at least half the distinct edges in the damaged components remain open. Fix Model and Split read the Keep painted feature preference. CLI repair always requests transfer. Topology changes clear texture-displacement paint as in Model.cpp. Unsupported repairs retain the input volume and write a CLI diagnostic. Run `bash oracle/cli/repair.sh target/release/orca-slicer` on Linux to compare the STL, reports and diagnostics for all 21 pinned OBJ repairs with a fixed clock. Overlapping open components share a repair unit for shell ordering. Collinear three-edge T-junctions split the long edge before hole filling. Opposite panel edges can snap across a partial overlap or a shorter inset edge before closure. Repair splits closed fans at non-manifold edges and vertices, removes collinear flaps, and fills long convex planar loops and groups of nested rims whose boundary edges are already Delaunay edges. General constraint insertion, non-planar loops over 200 edges, competing snap targets on one face and complex intersection regions remain open. Local intersection repair handles compact disks, including sharp-edge partitions, Delaunay triangulation, refinement, projection and the volume rollback check. Refinement stops with an error beyond 4,096 patch vertices. Repeated expansion of failed regions is still missing. Append `--handy` to the repair check to include the nine bundled DRC models. All nine repaired STL files and reports matched on Linux. The reference repairs 407 intersection pairs in 3DBenchy, 5 in OrcaCube_v2 and 3 in OrcaToleranceTest.

Prepare opens STL, OLTP, OBJ, 3MF, STEP, SVG, AMF, Draco, FBX, GLB and glTF models through the file picker or drop target. ZIP selection stages model files and relative resources. STEP exposes deflection and compound splitting. OBJ and scene colors can be mapped to existing or new physical filaments, or skipped. Auto-merge reuses an installed filament within CIEDE2000 distance 5. At the 32-slot limit additional colours use the closest available slot. Changing Color Count or Smooth Level requires Apply before Confirm. Auto uses the current smoothing level. One-click CMYW and RYBW use the packaged standard recipes. The dialog stages ingredients and mixtures until Confirm, reuses ordered recipes with matching ratios and shows their final project numbers. Reset returns to automatic matching. Decompose Color on a row uses the installed physical materials or a standard recipe, counting staged ingredients toward the slot limit. Imported physical filaments precede mixed entries, including when an older model is restored with Undo. The desktop uses adaptive or fixed Lab palettes and splits low-poly vertex colors. For retained textures, conversion subdivides to at least 10,000 faces, sharing edge midpoints while preserving UV seams, then samples seven points per face. The Original view keeps the input mesh. Faces without retained UVs still use their original samples. The displacement library lists shipped and user images. See `oracle/texture/color.py` for palette and triangle comparisons. The smoothing check compares ordered faces, label decisions and exact vertex bits on flat, curved and folded grids and tetrahedra. Build the probe with `bash oracle/reference_program.sh oracle/texture/smooth.cpp /tmp/orca-smooth`, then run `cargo build -p orca-project --example smooth_replay` and `python3 oracle/texture/smooth.py /tmp/orca-smooth target/debug/examples/smooth_replay`. Inconsistent winding can be repaired before smoothing, with colors transferred by nearest triangle at each new centroid. Failed initial conversions warn and keep geometry, preserving other batch members. For open colored meshes the import dialog offers Import without repair, Repair and import, or Cancel before computing the palette. The low-poly vertex path skips this choice. Optional repair reuses Fix Model and transfers colors by centroid. If the standard table is absent, the decomposition dialog offers the original equal-part yellow/cyan and yellow/blue fallbacks. Apply and Auto recompute colors in the background. Cancel restores the applied controls and keeps the previous mapping. Cancellation is cooperative, so an in-progress subdivision or smoothing pass may still finish. Initial color conversion also runs in the background after file decoding and any repair choice. Cancelling it discards the entire staged batch. A previous conversion must finish releasing its working memory before the next runs. Complex non-manifold repair remains open.
Import Model shows a depth-tested preview of the staged mesh. Drag to rotate, right or middle drag to pan, scroll to zoom and use Reset to restore the initial camera. Hover Original or Multi-Color to compare the source and clustered colors with the filament mapping. Original renders linked and embedded images with repeating, bilinear UV sampling. Preview retention shares 128 MiB across the batch for decoded pixels and UVs. Images beyond that allowance, the adapter dimension limit or the separate 128 MiB GPU image budget use face colors. Original uses area-weighted vertex normals and the processed views use face normals. Exact layout and driver-level rendering parity remain open.

The Prepare toolbar menu opens variable layer editing, arrangement and orientation controls, assembly view and plate settings. Layer edits use the slicer profile functions. Assembly projection is read-only. Plate names, locks and overrides are saved in 3MF. Custom layer sequences and 3D mouse support are incomplete. Set `ORCA_GUI_LAYERS=1` in the native flow to inspect the panels.

The Filament tab shows Setting Overrides for retraction, tool changes and ironing. The Extruder page includes Retraction and Z-Hop. The layout replay in `oracle/gui/tables.py` covers machine limits, custom settings and all active preset keys referenced in the builders. The pinned SLA builders register no fields.
The sidebar groups embedded, user, system and optional unsupported presets. Filament choices check both the active printer and process. Compare priorities with `python3 oracle/gui/chooser.py`. Bundle and live AMS entries remain open.

The sidebar restores the saved settings mode and the developer override. Field labels distinguish system and modified values using the configured hex colours.

Publish 3MF (File menu, Ctrl+Shift+E) writes chosen printer, filament and process settings into a project for others. Opening such a file applies them to the reader's own presets. `oracle/publish/compare.py REFERENCE RUST SEED COUNT [import|export]` compares both directions with PublishSettings.cpp. `ORCA_GUI_PUBLISH=1` drives the window. Extruders are tabs instead of a switch, and a gradient is a colour ramp instead of a plot.

Search finds settings across presets, plates, objects and parts. The parameter table edits names, printability, filament, process overrides and resets. Compare its ten data columns with `python3 oracle/gui/tables.py` and inspect Search and the grid with `ORCA_GUI_PARAMETERS=1` on the desktop flow. The flush dialog recalculates single-colour pairs per nozzle. Multi-colour blends, automatic nozzle assignment and cell-range paste are incomplete.

Filament grouping supports project-wide and plate settings, including Same as Global, left/right drag and drop, mixed-slot component handling and physical nozzle flow selection. Filament-Saving Mode uses the slicing solver and Convenience Mode uses a compatible connected printer's AMS inventory. On Linux, a Bambu dual-nozzle slice opens the grouping dialog before starting. The `ORCA_GUI_GROUPING=1 python3 oracle/gui/flow.py OUTPUT` replay changes an H2D assignment, checks the sliced archive and inspects the saved project. The non-Linux hover popup, in-dialog physical nozzle setup and a window replay of live Convenience Mode remain open.

Search finds settings across presets, plates, objects and parts. The Object/Part Settings table edits names, printability, filament and supported process overrides. Its category, column and ordering declarations are compared to 116 original field declarations by `python3 oracle/gui/tables.py`. Some fields, including ironing expansion, still lack a Rust object or part owner. Native layout and multiselection parity remain open. Filament swatches edit solid colours and ordered gradients with opacity, palettes and favourites. Screen sampling is unavailable. The flush dialog recalculates single-colour pairs per nozzle. Multi-colour blends, automatic nozzle assignment and cell-range paste are incomplete.

Help opens Troubleshoot Center and Check for Updates. Troubleshoot Center copies local system details, exports the loaded-profile overview and packages session or stored logs locally. Check for Updates fetches release notes on click, respects the stable-only preference and opens the release page on a second click. Leaving an external G-code preview for a new project and stopping a print use confirmations from ReleaseNote.cpp. Run `ORCA_GUI_HELP=1 python3 oracle/gui/flow.py SCREENSHOT_DIRECTORY` to check exports and application update notes under Xvfb with a loopback release server. The telemetry prompt has no caller in the pinned source. Cache cleanup rebuilds bundled profiles and requires a manual restart. Firmware release notes, networking plug-in OTA and cloud confirmations remain open.

The desktop checks the filament library after startup and a printer vendor the first time it becomes active. It verifies the archive checksum, size, paths and version before offering an update. Forced JSON updates install automatically once preset edits are resolved. Replacements are limited to the vendor in the system preset directory. The window replay is `ORCA_GUI_VENDOR_UPDATE=1 python3 oracle/gui/flow.py OUTPUT`. At every start, the vendors of the chosen printers and the filament library are installed again when they are missing, damaged or older than those shipped, and the other vendors of the program are removed, as `check_installed_vendor_profiles` does. New-vendor discovery, the separate printer-resource updater and recovery from a power loss between renames remain open.


ZIP import opens Archive preview with an individual checkbox for each supported model entry. A ZIP with one model starts with that model selected. All and None change the archived selection before Open. Model links use a download progress window with Cancel and then open the completed model through the normal import path. The downloader stages files in the download directory, limits their size and preserves any existing file of the same name. Explicit loopback links also work after confirmation. Use `ORCA_GUI_FILE_ARCHIVE=1` and `ORCA_GUI_MODEL_DOWNLOAD=1` with `python3 oracle/gui/flow.py OUTPUT` to check selected ZIP members and a loopback model link. Use `ORCA_GUI_MODEL_DOWNLOAD=cancel` to verify partial-file cleanup. Folder checkboxes, authenticated MakerWorld downloads, pause and resume, and the Bambu networking plug-in and virtual-camera installer dialogs remain open.

### Prepare shortcuts

The unimplemented shortcut ID is `mouse3d_settings`. The standalone G-code preview offers Reload from disk and F5. It re-reads the source while keeping the previous preview if the file cannot be opened. The belt tool marker follows the toolpath and tilts with the nozzle axis in the designed view. Each file or plate starts with zero pressure advance. Use `ORCA_GUI_RELOAD_GCODE=1 python3 oracle/gui/flow.py OUTPUT` for the desktop path and `pressure_advance_is_local_to_the_processed_job` for the processor check. Outside the standalone G-code preview, F5 opens the configured Device page or printer web address. The table has no default key for the eight `go_to_*` actions. Preview handles its layer, move and G-code keys separately.

Shift-drag selects projected triangles, including hidden geometry. The object tree renames objects and volumes, drags objects within a plate and compatible parts within an object, selects instances and volumes, assigns filaments, creates primitives, edits height ranges and supports split, assembly, repair, replacement and simplification. Height-range endpoints are editable in the tree and support a decimal comma. The range controls fill a gap, extend the last range or split a range while retaining the upper range settings. Per-object and per-range layer heights use the configured nozzle limits and offer Adjust or Ignore. Use `ORCA_GUI_OBJECT_DETAILS=1 python3 oracle/gui/flow.py OUTPUT` to inspect the range editor and Object/Part Settings and check the saved range and both object and part wall overrides. Run `python3 oracle/gui/objects.py` for the C++ split, merge and primitive angle comparisons. Ctrl+click selects several parts or copies of one object, which move, turn, scale, mirror, align, copy and disappear together. Undo restores objects, plates and tower places and leaves settings alone, as in `Plater::priv::undo_redo_to`. D toggles Auto Drop after an object-list click and opens displacement painting on the canvas. The tools support angled cuts with plane drag, flip, contour reassignment, dovetails or multiple connectors, face lists, metric or imperial measurement rows with clipboard copy, part assembly and simplification, brush and fill tools with horizontal sections, draggable brim points, editable multiline text and embedded SVG on six sides, eight displacement slots with triplanar, cylindrical or spherical projection, face alignment and multipart booleans including crossing closed meshes. Full interactive gizmos, per-instance editing, multi-slot texture editing, automatic clipping of exclusion previews, mouse-device support and persistent viewport preferences remain incomplete. Use `ORCA_GUI_PREPARE=1` with the desktop flow to capture painting and cut.

## Platform checks

`.github/workflows/platforms.yml` runs the workspace tests on Windows, ARM macOS
and ARM Linux, builds the program there and on Intel macOS and x86-64 Linux, and
slices random cases with the official release for that system and with ours
(`python3 oracle/platforms/native.py OFFICIAL OURS OUT SEED COUNT`). On ARM ours is
compared with the official x86-64 results, since the official ARM releases round
differently. Results also depend on the C library of the system: before glibc 2.41, `acosf`,
`atan2f` and `tanf` have other last digits on ARM than on x86-64, so 1 of 240 cases differs
on Ubuntu 24.04 for ARM, and the ARM comparison runs on Ubuntu 26.04. On ARM macOS 5 of 120
cases of seed 7101 differ by 0.001 mm in some lines from the ones on Intel, for the same reason. Exit codes
and every output byte except the time stamp have to match. Tests whose results
were recorded with glibc and depend on the last digit of its sine and cosine run
on Linux only. `oracle/platforms/check.sh` compiles the test code for the other
systems on Linux. The AppImage recipe is in `scripts/appimage.sh`.

On Windows Server 2025 all 240 random cases (seeds 7100 and 7101, 118 of them
sliced) equalled the official Windows release in every byte. It took 365 s with up
to 262 MiB, ours 211 s with up to 213 MiB. The same cases agree on x86-64 Linux.
`oracle/platforms/window.py` drives the packaged window there: it opens a model,
slices it and exports the G-code. On Intel macOS all 120 cases of
seed 7100 (90 sliced) equalled the official macOS release: 538 s and up to 203 MiB
for the official one, 294 s and up to 135 MiB for ours. The window opens, slices and
exports on ARM macOS too. The jobs for macOS run after a merge, since those machines
are scarce.

When a case differs, the original runs up to 12 more times. Some of its messages
name whichever object its threads reach first, for example the one in a path
conflict, and ours has to be an answer that the original really gives.

The original checks all objects at the same time whether they need support, and only the last warning reaches `result.json`.
For two equal objects (seed 7101, case 109) 13 of 24 runs of the official program named the first one and 11 the second. So
the comparison ignores the number that tells such copies apart, and nothing else of the warning.

## Units

"Rechecked" means that the other of the two authors ran the comparison with new random seeds.

| Unit | Crate | Author | Comparison with the C++ code | Rechecked |
|---|---|---|---|---|
| Model cuts (partial) | `edit` | GPT-6.3 Astra | `oracle/edit/run.sh` seeds 491 and 917, 1,000 iterations each. Plane cuts, painted facets, contour reassignment, grooves and connector volumes on boxes, six shipped STL inputs including one load rejection. Seeds 611 and 993 add 240 exact plug, dowel and snap requests. Multiple instances, arbitrary modifiers and interactive placement remain unverified. | pending |
| Painting strokes (partial) | `model`, `edit` | GPT-6.3 Astra | `oracle/edit/brush.py` seeds 611 and 993 with 2,100 iterations each. Two C++ runs and Rust matched 12,684 requests including spheres, circles, 2D and 3D capsules, height ranges, smart and bucket fills, edge detection and gap fills. Covers all four channels, clipping, nonuniform scaling and overhang filters. Long interactive sequences remain unverified. | pending |
| Simplification and layout (partial) | `edit` | GPT-6.3 Astra | `oracle/edit/run.sh` seeds 491 and 917, 1,000 iterations each. 2,012 simplification requests, 2,000 boxes for face placement, alignment and ears, 2,000 convex shell repair requests. Two C++ runs and Rust matched. `bash oracle/edit/run.sh --broken SEED 200` matched 2,400/2,400 each for seeds 491 and 134 and 2,397/2,400 for seed 917 across 12 families. All 600 new perforated-cap cases matched. Seed 917 mixed cases 34, 49 and 93 retain the original Rust branch’s output and differ from C++ in the reversed-shell counter. The comparison checks ordered vertex bits, ordered triangles, success, modification and all six counters against two C++ runs. Part and parent alignment, complex faces and ear isolation remain open. Split, merge and conversion reuse `model`. | pending |
| Mesh booleans (partial) | `edit`, `gui` | GPT-6.3 Astra | `oracle/edit/boolean.py` matched C++ byte for byte for mcut union, difference and intersection. `crossing` (150 pairs each for seeds 77123–77125, 125 each for 88001–88003) produced 2,475 closed manifold outputs on rotated boxes, cylinders and spheres. All 825 union-plus-intersection volume residuals were nonzero and within the computed f32 rounding bounds (maximum below 0.000180 mm³). `special` (75 random pairs each for seeds 87701–87703) matched 675 flat-box/torus operations and repeated 15 fixed operations on a U in both orders, a tube and two open sphere placements. Also matched 24 box contacts. A second round with unused seeds (`crossing` 150 pairs each for 61001 and 61002, `special` 100 pairs each for 61003–61009) matched 3,104 of 3,105; row 123 of seed 61004 has the same triangles but lists the two patches it adds in the other order, which is a known difference. Twelve sphere, torus and cube pairs with up to 40,000 faces matched too and took about a third of the time. General open meshes and degeneracies remain unverified. Crossing CGAL is unsupported. | Opus 5.6 and Sonnet 5.6 |
| Measurement and assembly (partial) | `edit` | GPT-6.3 Astra | `oracle/edit/measure.py` and `planes.py` seeds 611 and 993. 40,000 feature pairs including skew circles, 8,012 plane and cursor requests including cylinders and six shipped STL inputs. Mixed arcs, broken boundaries and assembly transform application need further coverage. | pending |
| Emboss (partial) | `edit`, `project` | GPT-6.3 Astra | `oracle/edit/emboss.py` seeds 601 and 903. Matched 800 centered TrueType words, 800 filled SVG paths and 800 extrusions. Seed 1919 matched 270 aligned multiline outlines. Both gaps, alignment and six surface directions round-trip in 3MF. Seed 716 matched cut2model on 304 C++ patches. All 304 full mesh dumps differ, including 165 vertex counts. Stroke styles, complex healing and CGAL triangulation remain open. | pending |
| Classic texture displacement (partial) | `edit` | GPT-6.3 Astra | `oracle/edit/texture.py` seeds 601 and 903. 4,024 matching requests including six shipped inputs per seed, two masks, five blends, four projections, smoothing and plate clamp. Colors uses physical filaments. Seed 1717 matched all 331,776 palette cells. Default v2, automatic mixes, UV unwrapping and world frames remain open. | pending |
| UV Editor (partial) | `edit`, `gui` | GPT-6.3 Astra | `oracle/texture/uv.py` compares planar charts, placement matrices, source maps and ordered boundaries. `edit_cube_and_bake` exercises island, edge and vertex edits and displacement. Curved LSCM charts, project persistence, custom seams, distortion and texture backgrounds remain open. | pending |
| Refined texture displacement (partial) | `edit`, `gui` | GPT-6.3 Astra | `oracle/texture/bake.py` compares subdivision, regularization, displacement, decimation and bake mode with flips disabled. `texture_on_painted_cube` checks asynchronous commit, stale results and undo. Whole-face masks across eight slots share refinement and blend in slot order on the Prepare worker. Split paint and existing annotations retain classic displacement. Automatic sizing, contour relocation, flips, T-junction repair and refined color output remain open. | pending |
| SL1 and SL1S archives | `sla` | GPT-6.3 Astra | `oracle/sla/stats.sh` compares all entry payloads and reimports both archives in C++. Rust reads profiles and reconstructs meshes. Legacy files without profiles and identical ZIP packaging remain open. | no |
| SLA layer merging and statistics | `sla` | GPT-6.3 Astra | `oracle/sla/stats.sh` compares the single-worker merge, tilt counts, volumes and times using positioned sections from the original. Parallel layer timing order and generated support geometry vary between C++ runs. | no |
| SLA layer rasterization | `sla` | GPT-6.3 Astra | `oracle/sla/run.sh` compares grayscale and PNG bytes for seeded polygons and sections of seven shipped STL files. `oracle/sla/cli.sh` compares the official refusal of SLA slicing. Supports, pad, hollowing, and drainage remain open. | no |
| Arrangement and orientation | `arrange` | GPT-6.3 Astra | `oracle/arrange/run.sh`, seeds 331 and 977. Two identical C++ runs. Exact on 2,000 plates, 2,000 tetrahedra, 325 shipped model placements and 325 model orientations. The remaining nine deviations came from bed overfit scoring, caliper height precision and coplanar hull merging. | no |
| CLI arrangement step | `plates`, `arrange` | GPT-6.3 Astra | `oracle/arrange/step.sh`, seeds 831 and 989. All 2,830 requests agree on glibc 2.44 and 2.39. Includes 2,000 single-plate cases with copies, towers, sequential printing, exclusions and oversized models, 200 each for multi-plate layouts, repetitions, assembly with optional calibration avoidance and auxiliary fan orientation, plus two virtual-bed regressions, three FirstFit ordering checks and nine real CLI contour sets covering polygon beds, rotations and degenerate towers. The headless harness uses upstream arrangement and model setters with the grid calculations from PartPlate.cpp. Compared official 3MF transforms at export precision and plate counts for seed 1 cases 3, 4, 11, 21, 32 and 38 and 40 cases each for seeds 712–716. All 206 matched. See the belt CLI runs below for placement. | no |
| Calibration prints | `calibration`, `export` | GPT-6.3 Astra | `oracle/calibration/build.sh DIR`, then `python3 oracle/calibration/compare.py DIR 9200 3 --extended`. Single-nozzle PA lines, patterns and towers, flow passes and YOLO, temperature, volumetric speed, retraction, VFA, shaping and cornering. 69/69 matched mesh and transform bits, changed options and custom code, with 63 whole slices identical apart from the timestamp and six identical belt refusals. Replacing `--extended` with `--presets PRESETS_ORACLE` matched three PA tower slices on shipped Creality, Prusa and Elegoo profiles. Seven original regressions in CI. With `--multi-nozzle`, seeds 9320 and 9321 compared 70 cases each using the shipped extruder and variant tables for H2D, H2C, X2D, Prusa XL 5T and Snapmaker J1 with randomized process and filament settings. The H2C cases include a simulated nozzle bank and manual bank selection for PA lines. All 140 setups and 116 complete G-code files matched apart from the timestamp. The other 24 files were Bambu flow passes whose process-local object IDs differed in the header and per-object and per-layer comments. Flow needs the original resource directory. Multi-plate PA runs in desktop Slice plate and Slice all. Printer-managed calibration remains open. | no |
| Clipper2 | `clipper2` | GPT-6.3 Astra | `oracle/clipper2/run.sh`: 217,256 cases; about 1.4 times the C++ run time on large contours | yes |
| Z-labelled clipping | `geometry` | Codex | `oracle/utils/clipz/run.sh --seed 73857` matched 228 pinned C++ cases, including signed areas, source labels, conversions and sorting. Region expansion calls the same implementation. | yes |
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
| Objects, regions, slicing into layers | `slicer` | Claude | `oracle/print/run.sh`: 16,800 identical requests including painted objects; 1 request in 2,400 crashes the reference (see the decisions). Re-using earlier results is missing | no |
| Layers up to finished fills | `slicer` | Claude | `STEPS=1 oracle/print/run.sh`: walls, surfaces, shells, bridges, fills, ironing, simplification and overhangs of whole objects, starting from the model; 6,000 identical requests (seeds 9500–9507, 9600–9607, 9700–9707, 9800–9807, and 30200–30207 with short filament lists and many equal ironing regions) | no |
| Walls, fuzzy skin, bridges, interlocking | `perimeters` | GPT-6.3 Astra | `oracle/perimeters/*.sh`, `oracle/bridge/run.sh`; 18,000 wall cases in the recheck | yes |
| Polygon triangulation (GLU) | `geometry` | Claude | `oracle/geometry/tess.sh`: 48,000 polygons, half of them degenerate, and 2,021 capped cuts | no |
| Object and support masses | `export`, `gcode` | GPT-6.3 Astra | See "Command line": `oracle/cli/options.py` covers statistics for two objects, an assembly, copies, supports, brim, raft and sequential printing, and `oracle/cli/arrange.py` compares the statistics of every run. A Rust test checks two instances with a modifier, separate bodies, support and plate totals. Belt statistics are checked by the arrange comparison. | yes |
| Mesh and paint inspection | `cli` | GPT-6.3 Astra | The same comparison, with random turned and arranged objects. All 20 upstream OBJ files under 1 MB matched with `--inspect-mesh --arrange 0`. The project reader's `split.3mf` paint report matched the official CLI. General 3MF input is missing. | yes |
| Timelapse positions and snapshots | `gcode`, `export` | GPT-6.3 Astra | `oracle/gcode/timelapse.cpp` and `timelapse_replay`, seeds 113 and 968. All 10,000 candidate rankings, picked positions and paths to X0 agree. The stored picker and farthest-point export cases agree on glibc 2.39 and 2.44. See "Whole slices". | no |
| G-code preview | `gcode-viewer` | GPT-6.3 Astra | `oracle/gcode_viewer/compare.py` seeds 84741 (50 pairs) and 85323 (100 pairs), generated and corpus G-code, 17 settings each. Seed 94133 (50 pairs) adds processor times, preparation, model/support/flush/tower metres, grams and calculated cost to vertex, range, legend, RGBA and visibility checks. Two 512×512 Mesa frames matched. Use `desktop` with egui 0.33 and wgpu 27. The host supplies shell triangles and applies edited ticks. Full GUI parity, belt placement verification, shadows, section cuts and order-independent transparency remain open. | no |
| G-code writer, reader, filters, time estimate | `gcode` | GPT-6.3 Astra | `oracle/gcode/run.sh`: 104,000 writer calls, 50,000 extruder states, 416 filter runs and 390 processor runs. Rechecked with new seeds and three other sliced files. Windows and plug-in post-processing and part of the processor's result are missing; forced ooze prevention with T1000 crashes the reference and is not compared | yes |
| Flat-bed brim | `brim` | GPT-6.3 Astra | `oracle/brim/run.sh`: 1,500 identical plates (seeds 994, 1721 and 58372). Includes automatic widths, ears, inner brims, multiple groups and instances, normal and tree supports. Belt brim is generated separately in `export` | yes |
| Layer fills and ironing | `slicer`, `fill` | GPT-6.3 Astra | `oracle/layer_fill/run.sh 55555 580` matched 8,700 layers from reference-prepared surfaces at both scales, including all 29 sparse settings, 113 multi-region models, 119 models with multiple body boxes and both ironing patterns. Random rotation draws use a per-operation seed as described in DECISIONS.md. | yes |
| Seam placement | `seams` | GPT-6.3 Astra | `oracle/seams/run.sh` seeds 40726, 43794 and 48109 matched 28,500 requests across both rows. On CPU 6, seed 48109 took 16.61 s in Rust and 18.43 s in C++. Includes all five modes, painted walls, precise modifiers and warnings, ray sampling, mesh reduction, spline fitting, scarf decisions and staggered starts. First-layer support distance is undefined upstream (see DECISIONS). Dense production meshes, support layers and G-code export remain unverified. | pending |
| Perimeter travel | `seams` | GPT-6.3 Astra | The same runs matched 750 plates for wall extraction, boundary routing and retraction, plus 1,500 plates for internal and external travel, detour limits and wipe decisions. Includes holes, concavities, multiple objects and instances. | pending |
| Normal supports | `supports` | GPT-6.3 Astra | `oracle/supports/run.sh` matched 5,000 models on seeds 7753, 390247, 880193, 411 and 692387. Both public generators started from real slices and walls. Includes grid, snug, rafts, bridges, paint, multiple filaments, ironing, interface loops, plate tilt and bed exclusions. Belt prints, large-printer scaling and per-layer nozzle mapping remain unverified. | pending |
| Wipe paths | `export` | GPT-6.3 Astra | `oracle/wipe_path/run.sh 88903 15000` matched 15,000 requests including arc fitting and zero gaps | no |
| Curled external perimeters | `slicer` | GPT-6.3 Astra | `oracle/curled/run.sh 88903 15000` matched 15,000 layer stacks including tied intersections. PrintObject calls only estimate_malformations, which uses get_flow_width and estimate_curled_up_height. The support estimator is commented out. | no |
| Z contouring | `slicer` | GPT-6.3 Astra | `oracle/contour_z/run.sh 88903 15000` matched 15,000 layer requests including sloped faces, misses, duplicate points and role filters | no |
| Filament grouping and flush order | `toolorder` | GPT-6.3 Astra | `oracle/toolorder/run.sh` matched 2,000 cases (316 and 55555), including all six flow solvers, saved alternatives, AMS matching, clustering and layer sequences. Seed 55555 took 0.329 s in Rust and 8.278 s in C++ on one core including JSON. | yes, seed 771 |
| Build volume and headless plates | `plates` | GPT-6.3 Astra | `oracle/plates/run.sh` seeds 54109 and 54110 matched 12,000 volume, path and model requests and 6,000 plate layout, CLI filament and tower requests. The tower comparison uses an explicit obstacle and disables purge in the tower. Plate edits and 3MF assignments have Rust tests. GUI spiral-setting prompts and G-code-only slice statistics are unsupported. | no |
| Wipe tower (partial) | `wipetower` | GPT-6.3 Astra | `oracle/wipetower/run.sh` matched seeds 316 and 925, each with 4,342 requests for parts of towers and 6,000 whole towers, half of each type, from planning to the last purge. Includes adhesion blocks, static nozzle groups, reverse travel for TPU and arc fitting. Seed 87201 adds the triangles of the finished tower and its brim (3,000 towers identical), which the window shows after slicing. Dynamic nozzle groups, and several adhesion blocks together with nozzle changes, remain open. | yes, seeds 316 and 925 |
| Print validation | `slicer` | GPT-6.3 Astra | `oracle/validate/run.sh` matched 21,500 requests across seeds 1841 and 7297, including collision geometry and skewed or mirrored copies. The errors depend on the order of objects in memory upstream when several are too tall, and follow the print order here. Belt validation also runs in the CLI corpus below. | no |
| Layer tool ordering (partial) | `slicer` | GPT-6.3 Astra | `oracle/toolordering/run.sh` matched 3,000 schedules, 100 Bambu dual-extruder schedules, 30 sliced cubes, 30 support schedules including belt bands and 60 per-copy wipe plans per seed (316 and 55555). Seed 55555 took 0.549 s Rust and 1.353 s C++ on one core. Manual and automatic dual-head maps, by-object scheduling, initial tools, single and dual-head change statistics, custom ticks, mixed splits, skirt and tower layers. Dynamic selector grouping, machine inventory integration and per-volume gradients remain open. | yes, seed 771 |
| Project and model files (partial) | `project` | GPT-6.3 Astra | `oracle/project/run.py` seeds 9517 and 9518, 1,200 per seed. Matched 2,400 BBS reads including 360 rejections, 2,040 saves, 4,080 cross-reads, 1,200 Prusa reads and 1,200 plain or zipped AMF reads. Real multi-object saves differ in XML order. Large files load: a 3MF with 2.9 million triangles in the layout of other programs took 1.4 s and 443 MiB, 865 MiB in the official program (measured once, by hand). `--test large_files` loads a STEP and an AMF file of 20 MB. An XML part that cannot be read by rows may hold 30 million nodes; the original has no limit. See below. | yes, seeds 771 and 772 |
| Shared tree support geometry | `supports` | GPT-6.3 Astra | The same requests compare radii, heights, collision and avoidance areas, wall restrictions and placement on the model. The Rust cache fills whole columns. | pending |
| Tree support stages | `supports` | GPT-6.3 Astra | Set `TREE_GENERATION` for `oracle/supports/run.sh`. Seeds 72531, 11907 and 867530 matched 1,000/1,000 each for `overhangs`, `contacts`, `columns` and `branches` (including smoothing). Full layers matched for hybrid polygon columns with and without rafts (`hybrid_raft`, `hybrid`) and standalone rafts (`raft`, `tree_raft`). The 6,000 hybrid prints took 3.83 s in Rust and 5.56 s in C++. | pending |
| Tree support layers | `supports` | GPT-6.3 Astra | `full` matched 1,000/1,000 each on 72531 and 925337. Pinned to CPU 2, support generation on 72531 took 3.756 s in Rust vs 6.318 s in C++ for 600 conventional trees and 10.921 s vs 13.520 s for 400 organic trees. `general` matched 1,000/1,000 each on 11907 and 867530 including ironing. On 11907, `vertical_paths`, `vertical_organic` and `organic` matched 1,000/1,000 each. `organic_settings` matched 500/500 on 654391 with varied spacing, slow angle, top density and taper. | pending |
| Organic roofs | `supports` | GPT-6.3 Astra | `roof` matched 4,000/4,000 on 72531, 11907, 867530 and 501931 (1.732 s Rust, 3.363 s C++). Nine former failures first diverged at tip placement along thin strips at the bed exclusion margin. Replay also covers smoothing, slicing tapered meshes and projecting interfaces. | pending |
| Tree lightning and belt | `supports` | GPT-6.3 Astra | `lightning` matched 1,000/1,000 on 22871. `belt` matched 1,000/1,000 each on 22871 and 395221. These comparisons set the shear, axis and shift on sliced objects and check support layers. Printer transforms, a separate global object Z offset and belt G-code are unverified. | pending |
| Command line (partial) | `cli` | Claude | `oracle/cli/*.py`, see "Command line" | no |
| Vendor caches | `presets`, `cli` | GPT-6.3 Astra | `oracle/presets/opc.sh` compares 73 release caches, 12,795 installed presets and regenerated bytes against C++ and JSON. CLI export with three inherited user presets matched all 790 settings. | no |
| Published projects | `presets`, `gui` | Claude Opus 5.6 | `oracle/publish/compare.py` matched 4,000 published configurations and, over seven seeds, more than 5,000 imports into random preset collections (skipped keys, replaced filaments, moved mixes, resulting configuration). | yes, 55 stored cases |
| Ramming editor, purge mode | `gui`, `presets` | Claude Opus 5.6 | `oracle/gui/ramming.py SEED COUNT` compiles the bodies of RammingChart.cpp with stand-ins for wx: 16,000 editors with 200,388 states over four seeds saved the same text, volume and time after presses, drags and time changes. `ORCA_GUI_PURGE=1` drives both windows on an A2L. The chart is always edited at its unscaled size. | pending |
| Preset files and bundles | `presets`, `gui` | Claude Opus 5.6 | `oracle/presets/bundles.py SEED COUNT` imports made-up JSON, ZIP, `.orca_printer`, `.orca_filament` and `.orca_bundle` files twice with random answers about presets that exist. 2,600 cases over twelve seeds gave the same files, questions and counts. `oracle/presets/run.py` imports the port's exports in C++. `ORCA_GUI_BUNDLES=1` drives export, both answers, import, the bundle list and deletion in the window. | pending |
| Presets (partial) | `presets` | GPT-6.3 Astra | `oracle/presets/run.py SCRATCH 8312 500` matched 73 vendors, 12,795 presets, 500 edits, 100 saves with metadata and editor settings, 300 embedded profiles and four installation trees. `physical.py SCRATCH CPP 8312 400` matched printer operations and cross-reads. Open areas include printer visibility and fallback, custom bed assets, cloud metadata transitions and malformed files. See Decisions §6 for unlinking a printer preset. | yes |
| Bambu device core (partial) | `device` | Codex | `oracle/device/run.sh --seed 43301 --count 120` matched full and delta status, bed temperature, fans, lamp status, HMS and print errors, legacy calibration results, discovery callbacks, AMS assignments and published commands. Includes printer JSON defaults and typed print parameters. See Decisions for transport and state coverage. Seed 99317 matched 140 device sequences covering these paths plus AMS edit, drying stop, firmware controls, and PA history requests and filtered results. | yes, stored sequences |
| Orca Cloud preset sync (partial) | `cloud` | Codex | `oracle/cloud/run.sh --seed 86851 --count 32` matched 272 pinned C++ cases and 32 encrypted envelope checks. The desktop opens provider login in the system browser, rotates the saved session, signs out, and syncs account presets. Orphaned sidecars survive restarts until a successful delete. Conflicts offer Pull or Delete and a confirmation for Force push. Run `ORCA_GUI_CLOUD_ACCOUNT=1 python3 oracle/gui/flow.py OUTPUT` for loopback sign-in, preset pull, file permissions and logout. `cargo test -p orca-cloud --test continuation` exercises the conflict and delete wire paths. A refused preset waits until it is saved again and does not stop the others; one over 1 MB stays local. The first sign-in offers to copy presets of the default profile to an empty account. WebView account pages and platform credential parity outside Linux remain open. | yes, stored sync requests |
| Network print hosts (partial) | `hosts` | Codex | The earlier 135 core, 18 device, and six cloud replays are supplemented by seed 39915 (38 cases for Duet DSF, pairing, slot queries, Digest and discovery) and seed 86429 (16 cloud cases including 100 MB chunk retries and cleanup). `oracle/hosts/ipv6.sh` compares two multicast queries and an answer. See Decisions for remaining platform and protocol differences. Seed 89003 matched 35 wire replays and confirmed the pinned libcurl auth-int body hash defect. It also compared the isolated UltiMaker DSF start method. | yes, stored HTTP and Flashforge replays |

Set `ORCA_SEED` to compare on other random inputs, or pass a seed to the scripts that take one.

## Laws for random input

`crates/properties` tests with proptest what has to hold for any input, not only for recorded cases: options and escaped
text read back what they wrote, templates and G-code lines never panic, 3MF and STL files come back unchanged, layers of a
box have its area, and damaged OBJ, STL, AMF, SVG, glTF, STEP and 3MF files always get an answer. Longer runs, also with a
folder of real files to damage: see its `src/lib.rs`. The first long run, 60,000 damaged copies of 149 upstream files, found
one crash (the convex hull of points at extreme distances), fixed and compared with the original on 3,000 point sets: 2,000
ordinary and flat ones agree but for one order of corners, and 934 of 1,000 with random bits as coordinates.

## Whole slices

The Rust integration suite `cargo test --release -p orca-export --test upstream_fff` covers 78 scenarios from upstream `test_print.cpp` (77 Rust tests) and all 25 scenarios from `test_perimeters.cpp`. The new cases exercise slice sharing, belt G-code and supports, filament shrinkage, tower clearance and wall generation. After tower planning, the engine checks the actual compacted tower footprint and each visit height for nozzle, toolhead, rod and lid clearance. Run `cargo test --release -p orca-export --example plate_replay stored_cases_are_identical` to compare the 53 stored G-code cases. The pinned C++ `fff_print_tests` passed 1,300 assertions with `[Print]` and 6,341 with `[Perimeters]`.

All 61 active cases in upstream `test_fill.cpp` have Rust coverage. The pinned C++ `fff_print_tests '[Fill]'` passed 41,109 assertions. Run `cargo test --release -p orca-export --test upstream_fff fill::` for the 65 Rust tests that cover path geometry, spiral inset walls, smoothing, rotation, adaptive density, bridge anchors, modifier flow in exported G-code and gap-fill order. Run `cargo test --release -p orca-fill adaptive::multi::upstream_fill` for the two adaptive cubic junction tests. The reference disables its adjusted-solid-distance case and one solid-surface section.

Run `cargo test -p orca-config -p orca-presets --test upstream_config` for 64 Rust tests porting 79 active `test_config.cpp` scenarios. The unauthored physical-extruder map at line 2018 has coverage in `effective_map_idex_ghost_color_regression_guard` and the `rules.txt` replays. The pinned file has 82 active cases and one disabled case.

- Line 322 is a C++ cereal archive round-trip for the dynamic config class.
- Line 659 is the commented-out JSON serialization scenario.
- Line 773 injects invalid UTF-8 into a C++ string. Rust config strings require UTF-8. The file-preservation case at line 783 uses a non-finite vector value to trigger a Rust serialization error.
- Line 1639 covers Rust value equality, declaration order and lookup. The C++ member addresses, comparison operator and class hashes have no equivalent on these Rust types.
- Lines 1720 and 1754 exercise equivalent option application. The C++ `apply_to` dispatch checks concern its class hierarchy.

The following `test_print.cpp` scenarios were skipped because their C++ APIs have no Rust counterpart:

| Upstream line | Scenario | Rust difference |
|---|---|---|
| 171 | Keep owned layers until a sharing object takes over | No slicing-pipeline plugin hook or in-place `Print::apply` object retention. |
| 595, 637 | Lifecycle events with and without metadata | No C++-style global lifecycle hook or previous-file export path. |
| 776 | Validate with a null warnings pointer | Rust returns diagnostics by value. |
| 1155 | Background-thread invalidation after an interrupted post-process | No C++ worker callback or retained on-disk result in the exporter. |
| 1316 | Export with a null result pointer | Rust returns G-code and processed results together. |
| 2628 | Invalidate only export on a precision change | Rust has no C++ print-step validity flags. |
| 2746, 2785, 2819 | Selective support invalidation and retained travel-lift geometry | Rust replaces objects on apply, so the C++ selective regeneration state and its assertions do not apply. |
| 3318 | Filament switcher invalidates tower and skirt steps | Rust clears and computes nozzle groups during apply and planning without step flags. |

The same Rust suite covers the saved-project basename (line 697) and renamed plate G-code with reused toolpaths (line 1120). Rust callers retain completed exports, so the C++ export-cache state checks do not carry over. The suite covers all 61 active fill scenarios and 56 of 57 multifilament scenarios. The integration, exporter and tool-order tests cover 27 of 32 nozzle-grouping scenarios. Run `cargo test -p orca-toolorder --lib transport` for independent AMS groups and clearing a mounted nozzle. The new multifilament cases exercise IMEX routing and heater lifetimes, variant-specific pressure advance and cooling, tower temperature waits and their timing, and per-filament wall flow limits. With the tower wait disabled, the Rust export matches the pinned upstream temperature trace and its timing tolerances.

| Upstream scenario still open | Missing Rust behavior |
| --- | --- |
| Multifilament, line 2303, “Reapplying an unchanged config after slicing reports no change” | Apply rebuilds the objects and has no unchanged status for an already-sliced print. |
| Nozzle grouping, line 775, “Regrouping or rewriting the filament maps changes the config-index generation” | Export computes the columns for its own plan and has no generation counter. |
| Nozzle grouping, line 791, “Re-applying an unchanged config after slicing keeps the result valid” | Apply does not retain the completed static slice. |
| Nozzle grouping, line 827, “A degenerate process variant map on a custom multi-extruder printer slices to a stable result” | Apply does not retain the completed slice after the UI writes the maps back. |
| Nozzle grouping, line 1109, “Selector write-back expands migrating filaments and survives re-apply” | Apply does not retain the selector result or its expanded columns. |
| Nozzle grouping, line 1289, “Selector slicing keeps the result valid across re-apply” | Apply does not retain the completed dynamic slice. |

The G-code tests port 43 of 44 scenarios from `test_gcodewriter.cpp` and 20 of 24 from `test_extrusion_processor.cpp`. Run `cargo test --release -p orca-gcode --test upstream_writer` for writer and processor checks, `cargo test --release -p orca-export --lib -- upstream_writer overhang::upstream` for origin and overhang sampling, and `cargo test --release -p orca-export --test upstream_fff -- gcodewriter:: extrusion_processor::` for full slices. The four shipped dual-nozzle scripts run when the pinned reference profiles are installed. The tower-ordinal fixture supplies a full flush block per nozzle, as required by `GCode/ToolOrdering.cpp:2954–2958`. The config cache case (writer line 439) expects C++ generation keys. The three precompute cases (processor lines 685, 737 and 806) require an alternate precomputation path, stale input to that path, or a nullable precomputed curl tree. Rust prepares its estimator directly from the layer below. The Catch2 benchmark (processor line 1098) has no correctness assertions. The curl reset scenario compares layer heights after reapply because Rust rebuilds layers.

`oracle/export/corpus.py SEED COUNT JOBS OPTIONS FILAMENTS TOWER OBJECTS [tree or timelapse]` slices upstream's test models with random shipped profiles, each with up to OPTIONS random changed settings, using the official binary. `oracle/export/compare.py PREFIX` slices the same models in Rust and compares every line except the one with the time of the export.

| Seeds | Changed settings | Slices of the official program | Identical |
|---|---|---|---|
| 11, 12, 13 | up to 40 | 704 | 704, after repairs |
| 14 | up to 12 | 454 | 453 at the first try, 454 after a repair |
| 15 | up to 25 | 335 | 335 at the first try |
| 21, 22 | up to 11, 3 or 4 filaments | 116 | 115 |
| 23, 24 | up to 11, up to 3 objects, 1 or 4 filaments | 47 | 47 at the first try |
| 25, 27 | up to 7 and tool change settings, 3 or 5 filaments | 101 | 101, after a repair |
| 26, 28 | the same with up to 3 objects | 46 | 45, after a repair |
| 30, 31 | the same, with tool selections in the templates, 3 filaments or 2 with 2 objects | 37 | 37, after a repair |
| 40, 41, 51, 53 | random settings of a prime tower of the second type, 2 or 3 filaments, up to 3 objects | 58 | 58, after repairs |
| 50, 52, 56 | the same with towers of the first type | 92 | 92, after repairs |
| 54, 55, 57 | the same with towers of both types, 2 or 4 filaments | 54 | 54, after repairs |
| 70–79 | tree supports, 1 or 2 filaments, with and without rafts and towers | 106 | 106, after repairs |
| 3912–3915 | timelapse, 1 or 2 objects | 52 | 49, with 3 belt printers refused |
| 3920, 3921 | timelapse with 2 filaments and both tower types | 23 | 23 |

The final `timelapse` argument prints snapshot coordinates, safety, clearance to X0 and the inline and farthest-point flags. It alternates traditional, smooth and farthest-point settings. The file omits `farthest_point_timelapse`, so the generator records it in `hidden` when enabled. Use 3, 48, 24 and 48 attempts for seeds 3912–3915, one filament, no tower and two objects for 3914–3915. Use one random option from 3915 on. Seeds 3920 and 3921 each use 20 attempts, two filaments, one object and `type2` and `type1` respectively. In 3920/8 the first filament change depends on a final T command without a newline. The reference scans only complete lines of the start script.

The final `tree` argument selects overhanging models and forces automatic or manual trees with default, slim, strong, hybrid and organic styles. Seeds 70–79 sliced 30, 12, 10, 9, 11, 11, 6, 5, 6 and 6 plates respectively. The first comparison matched 94. Repairs covered travel around support contours, percentage line widths, branches on avoidance boundaries and narrow holes in organic supports. The five earlier trees (`s41_50`, `s50_14`, `s50_24`, `s54_14`, `s56_83`) also matched. Manual OBJ cases have no painted facets. The stored tree cases `s71_8`, `s75_2` and `s75_7` matched with glibc 2.39 and 2.44.

To repeat, use 38 attempts for seed 70 and 13 for each later seed, 3 jobs and 1 random option. Use 2 filaments for 77–79, tower 1 for 78 and 2 objects for 76 and 79. Otherwise use 1 filament, tower 0 and 1 object. Compare with `python3 oracle/export/compare.py s7 4`.

Two of the slices with several filaments differ or are refused:

- In one of seed 21, `flush_multiplier` is below 1. The file holds the rounded product with the purge volumes, so the comparison cannot recover the volumes. Later seeds use 1 or more.
- In one of seed 28, two objects lie beside the bed. The official command line leaves them out, and so does this program. The replay program does not, so the generator now skips such plates.

Printers with several nozzles need the last argument `nozzles`, and Bambu Lab printers `bambu` or `bambu-nozzles`. For seeds 801–806 (Bambu Lab printers with one nozzle, up to 3 filaments, prime towers and up to 3 objects) all 170 files in the current replay cache are identical, including s802_9. For seeds 821–827 (up to 4 filaments on Bambu Lab printers with several nozzles, with towers, nozzle changes and maps chosen by hand) 190 of 192 are identical: s827_31 has random fuzzy skin, and s821_48 only fails in the replay program, while the command line program writes the same file. The original names objects by numbers from a count of everything it ever made, so comparisons only use their order. Outside belt mode it skips belts when changing random options or using multiple filaments, and the filaments of a plate share their type. The file leaves out `bed_temperature_formula`, so the generator writes it to `hidden` beside the file. Fuzzy skin is not compared there because upstream seeds each worker from the random device. Slices are stored in `oracle/export/cases` and run with `cargo test`.

Bambu Lab printers with several nozzles can move filaments to other nozzles between layers (`enable_filament_dynamic_map`). The last argument `dynamic` makes such cases, with towers, several objects and objects printed one after another. For seeds 851–857 and 861–863 `slice.py` matches all results, including the errors. `compare.py` differs only in cases where a hidden setting of the official program (`bed_temperature_formula`) is guessed wrong by the harness. Projects saved from these cases match in seeds 91–93 of `export_3mf.py loose`. When a template selects tool -1, the original reads in front of a list and finds a flow of zero in the pressure equalizer; the rewrite uses zero without the bad read. Printers of other vendors keep a filament for each nozzle and only take the order of this mode (18 of 18 slices with two nozzles match; the original crashes with more).

Mixed filaments, which other filaments print together, need the last argument `mixed`, `mixed-bambu` or `mixed-nozzles`. For seeds 831–835 and 841–847 (up to 5 filaments, gradients, curves, towers, several objects and nozzles) all 139 files are identical. `ORCA_PARTS=1` makes `arrange.py` join the models into one object, so that gradients run through each part: seeds 9401–9403 match 48 of 48. Objects that print one after another only announce the filaments of their settings, so a component can be missing there; the original then goes on with the data of the next filament, and so does this program.

Seeds 9302–9305 matched all 561 G-code files from printers with nozzle-specific limits (139), common exclusions (160), startup detours (120) and sequential copies requesting a prime tower (142). The original switches the tower off for these copies. Older seeds 30 and 75 matched all 38 files.

IMEX replay matched 105 slices each in copy, mirror, primary, iq-copy, iq-mirror, mc-copy and mc-mirror modes (seeds 9311–9317), plus seven two-filament mc-copy slices (9318). The `bambu-extra` mode extends shipped Bambu profiles to three or four heads with complete flush tables. All 133 successful slices on 9320 matched. This exercises longer nozzle lists with ordinary left/right assignments. Static ordering cannot safely print from a third group. Pipeline plug-ins remain unsupported.

### Belt printers

The CLI uses the regular arrangement path and checks the infinite belt edge. Slicing rotates and lifts the centered mesh and moves print heights into the shared plate frame. Normal and organic support generation use local heights. Tilted contact strips produce the brim on object layers and on earlier layers ahead of the object. Tool ordering, travel, extrusion speed, cooling and the machine transform use the belt settings. The statistics processor maps moves back into the model frame. The project comparison (`python3 oracle/cli/project.py 9324 108 1 belt`, using the two-object 72642 cache) matched 108/108 projects with a separately marked purge object.

Run with `ORCA_ORACLE_CACHE=$HOME/.cache/orcaslicer-rs/belt-72641` to keep the new cases separate from the sorted list used to choose printers in the existing CLI seeds. With three cores, `python3 oracle/export/corpus.py 72641 76 3 0 1 0 1 belt` produced 65 G-code files and `python3 oracle/export/corpus.py 72642 56 3 0 2 1 2 belt` produced 17. There were 28 additional error reports and 22 layouts too wide for placement. The mode selects IdeaFormer and Printcepts profiles, varies axis, rotation and independent frame tilt, and covers brim, supports, raft, multiple objects and filaments, tower settings and sequential printing.

The release replay (`python3 oracle/export/compare.py s7264 1`) matched all 82 files. Another 130 attempts with seed 9322 and the same arguments as 72641 matched all 113 G-code files and all 130 CLI outcomes. `python3 oracle/cli/slice.py s7264 1` matched all 110 outcomes, including 28 errors, with no random skips. For `s72641_10` (extruder_idler.obj, −45° around Y, organic supports), clipping the collision polygons at the first subtraction restored all 7,321 branch regions and the resulting G-code.

With the normal cache, `python3 oracle/cli/arrange.py 9001 40 3` matched 40/40, including statistics. The two belt projects `s5_9` and `s6_14` match as well.

`cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` passed (167 tests on glibc 2.44). The three new belt tests also passed with the Ubuntu glibc 2.39 loader. They check the reversed brim strip, bidirectional speed transitions and signed rounding at a split.

The window adds the purge bar (`crates/gui/src/belt_tower.rs`) when a plate uses more than one filament, sizes it anew when the parts or settings change, and keeps its strip and the brim edges free when it arranges the parts. `python3 oracle/gui/belt_tower.py REFERENCE 90101 20000` runs the sizing code of the original; all 20,000 cases agree exactly, and 120 of them are a test. Arranging on belt plates has only been checked for what it keeps free, not against the original window.

### Speed

`python3 oracle/cli/speed.py PROGRAM [RUNS [NAME...]]` runs the official program and the port in turn with the same settings (X1 Carbon 0.4 nozzle, 0.20 mm Standard, Bambu PLA Basic) and compares the G-code. On 2026-12-30 on 16 cores that other work kept busy, one run each, official / port:

| Workload | Wall | CPU | Peak memory |
|---|---|---|---|
| Orca cube | 2.43 / 0.79 s | 6.3 / 3.8 s | 326 / 182 MiB |
| 3DBenchy | 2.10 / 1.61 s | 8.3 / 6.3 s | 403 / 233 MiB |
| 3DBenchy, 0.08 mm layers | 3.01 / 2.25 s | 13.8 / 10.5 s | 468 / 274 MiB |
| 3DBenchy, normal supports | 2.53 / 1.68 s | 9.9 / 6.7 s | 422 / 245 MiB |
| 3DBenchy, 4 filaments | 2.48 / 1.90 s | 9.0 / 6.6 s | 426 / 264 MiB |
| Stanford Bunny | 2.93 / 2.36 s | 19.4 / 16.0 s | 589 / 428 MiB |
| Stanford Bunny, tree supports | 4.56 / 4.74 s | 34.5 / 33.9 s | 789 / 561 MiB |
| Stanford Bunny, slim tree supports | 6.06 / 3.88 s | 48.7 / 20.5 s | 752 / 492 MiB |
| Printer test plate | 1.86 / 1.39 s | 8.8 / 6.2 s | 429 / 244 MiB |

The G-code was the same in all of them. Tree supports take as long as in the original. Over 180 random slices (`oracle/platforms/native.py`, seeds 8301 and 8302, all identical) the official program took 358 s with up to 298 MiB and the port 183 s with up to 157 MiB. Loading all 12,795 presets takes 1.5 s. Large projects are not measured.

## Command line

`crates/cli` builds the program. The scripts compare it with the official program. They need the slices that `oracle/export/corpus.py` stored, and `target/resources` must point to the resources of the official release.

| Script | Compares | Result |
|---|---|---|
| `python3 oracle/cli/slice.py s 3 13` | G-code, `result.json` and exit code of every 13th stored slice | 296 of 296. Of every 41st, 93 of 94: `s10_28` has fuzzy skin, see below |
| `python3 oracle/cli/options.py 3` | output, exit code and files of 103 hand-written command lines; `seed=N` adds 40 random ones | 102 of 103, seeds 501 and 502: 80 of 80; the other one packs 32 equal boxes in another order |
| `python3 oracle/cli/settings.py s58_` | the merged settings | 14 of 14 |
| `python3 oracle/cli/user_presets.py` | presets of the user | 21 of 21 |
| `python3 oracle/cli/arrange.py SEED 40 3` for 1, 712, 714, 715 and 716 | whole runs including all plates and statistics | 197 of 200 matched initially, all 182 statistics files identical. The three remaining cases matched on replay. Cantilever reach uses the nearest rim vertex (1/38 and 714/22). File placeholders count only instances on the current plate (715/15). |
| `python3 oracle/cli/project.py SEED COUNT JOBS [presets] [options] [old]` | slicing 3MF projects: G-code, `result.json`, exit code; with replaced presets, more options, and old or damaged files | 5 with `presets`: 40 of 40; 6 with all three: 59 of 60 (the other one crashes the reference); 21: 40 of 40 |
| `python3 oracle/cli/export_3mf.py loose\|project SEED COUNT JOBS all [pictures] [more] [presets] [options] [old]` | `--export-3mf`: every part of the written project, `result.json` and exit code | loose 716: 60 of 60; project 6 with `pictures more`: 24 of 24; 21 with `presets options old pictures`: 60 of 60; 5 with `pictures more presets options`: 59 of 60 and 22 with `pictures presets options`: 28 of 30 (the other three crash the reference) |
| `python3 oracle/cli/export_3mf.py foreign SEED COUNT JOBS` | the same with 3MF files as other programs write them among the models | 1: 100 of 100; 2: 100 of 100; 3: 199 of 200, where one object lies 1 nm off (see the packing differences below); 4: 80 of 80; 5: 98 of 100, one with an object 1 nm off and one with painted fuzzy skin, whose walls both programs draw at random |
| `export_3mf.py loose\|project ... repeat`, and projects of the `nozzles` cache | `--repetitions`, and printers with several nozzles | `repeat`: 72 of 72; several nozzles: slicing 64 of 64, export 60 of 60, projects 50 of 50 |
| `python3 oracle/cli/project.py SEED COUNT JOBS update\|scripts [old]` | `--uptodate` and `--skip-modified-gcodes` with projects | 170 of 170 |
| `ORCA_CASES='s8[02]' python3 oracle/cli/project.py SEED COUNT JOBS switch` | projects moved to a printer with other nozzles, with settings per nozzle on the objects | 8301–8303, with process presets generated from the reference: 159 of 160 (one crash of the original, equal when repeated); 8302 and 8405 with the shipped files: 70 of 70 |
| `ORCA_CASES='s8[02]' python3 oracle/cli/project.py SEED COUNT JOBS skip\|gcodes` | `--skip-objects`; `--load-custom-gcodes` with right and broken files | 8402 `skip`: 40 of 40; 8403 `gcodes`: 40 of 40. Exported projects with `export_3mf.py project`: 60 of 60 and 24 of 24 |
| `python3 oracle/project/foreign.py SCRATCH SEED COUNT` | reading files of other programs, with both readers | seeds 1 to 7: 21,000 of 21,000; 8 to 10, with names of files in other letters: 9,000 of 9,000 |

With filaments spread over several nozzles (`ORCA_CASES=s82`): `slice.py s82` 395 of 396, the other one being random fuzzy skin; `arrange.py` seeds 9101 and 9103 100 of 100; `export_3mf.py loose` seeds 9102 and 9104 80 of 80. With mixed filaments (`ORCA_CASES='s8[34]'`): `slice.py` 326 of 326, `arrange.py` seeds 9201–9211 and `export_3mf.py loose` seeds 9301–9303 all identical.

The scripts run themselves again with at most 12 GB of memory (`oracle/limit.py`, `ORCA_MEMORY`), since many slices at once could make the system kill the whole session.

The official program opens its window when a command line names no action. The scripts always name one and hide the display. They ignore the time of slicing, and count a file as "not compared" if its start code draws random numbers.

The reference now and then dies with `free(): invalid pointer` (exit 134) when many programs run at once. Repeat such a case alone.

On Linux, `bash oracle/cli/timing.sh target/release/orca-slicer` fixes the wall clock for both programs and compares complete reports and G-code. Its `--assemble` cases check the actual Bambu object labels throughout the file for one and two cube inputs. The broader corpus comparison still compares label order only. Four sliced 3MF checks compare entry names in order and every uncompressed byte, including first-layer IDs, for an arranged cube, a pre-positioned cube, two cubes assembled into one object and a re-export of the original sliced cube. Reopening restores the sliced filament map only when loading settings and only after the archive has supplied the matching plate. The script also checks object labels with clones and repeated plates. ZIP compression and container headers are unverified. For three separate cubes, the reference wrote model settings in object order 4,2,6 on six runs and 4,6,2 on two runs with the same wall clock. The original iterates a map keyed by object pointer. Rust wrote 2,4,6 in the observed case. Five fixed-clock exports of the reference auto_pa_line_dual.3mf also produced five ZIP object entry orders and three object orders in model settings. The reference adds object entries from parallel workers under a mutex (bbs_3mf.cpp). These differences still fail strict comparisons. This difference remains open. Project imports and other object-ID sequences need separate verification.

Linux `--pipe` reports progress through the nonblocking callback. `--export-slicedata` writes per-plate JSON and `--load-slicedata` accepts legacy XY polylines. The reference falls back to slicing its own XYZ output. Run `python3 oracle/cli/slicedata.py s9302_ 105` on the exclusion corpus to compare exports, ordinary reloads and legacy reloads. Set `ORCA_FIFO=1` to use named pipes. All 105 JSON exports and 315 G-code files, reports and exits matched. `python3 oracle/cli/slicedata.py s9302_ 105 both probe` also matched 105 changed G-code files after reducing cached flow. The strict progress check flagged three records across these 420 runs (see DECISIONS).

A project that moves to a printer with other nozzles without a process preset needs `BBL/process_full/*.json`, which the official release does not contain; both programs then report a missing file. All 120 two-plate projects on seed 9306 matched, including the precise seam warning on the second plate.

Assembly lists load STL and OBJ copies, merged volumes, plate settings and height ranges. Vertex and MTL colours become painted filaments. As upstream, textured OBJ assemblies keep their assigned filament. The project library samples PNG and JPEG textures separately. Compare OBJ, glTF and FBX samples with `python3 oracle/formats/jpeg_samples.py CPP RUST` (Pillow). The 972 comparisons cover RGB, grayscale and CMYK, baseline and progressive encoding, subsampling and all eight EXIF orientations. `oracle/formats/compare.py CPP 9101 300` matched 422 model dumps including 37 errors. `oracle/cli/assembly.py 9102 14 2` matched 13 runs through slicing and 3MF export. Case 3 crashes upstream and returns a data error here (DECISIONS §6). Other JPEG encodings, texture subdivision and exhaustive large palettes remain open.

The CLI loads AMF and float-position Draco meshes. The project library writes model-only Prusa 3MF and Draco, and reads SVG outlines as 10 mm prisms. Compare with `oracle/formats/archives.py CPP 9104 25` and `oracle/cli/formats.py CPP 9105 14`. Binary STL colour fields are ignored upstream and here. Prusa export omits print presets, thumbnails, custom G-code and SLA data. The OCCT 8.0.1 port covers multi-wire triangulation, circular sampling and analytic grid generation. NanoSVG primitives and closed line, quadratic and cubic paths match 700 generated prism dumps including seed 50111 case 105 after closing the projected wire. The CLI uses this native path. After preserving links during gap repair, 8,700 random wires matched including triangle order. The native path also handles holes, group transforms, rounded rectangles, arcs and stroke offsets. At cd40efa4, `oracle/formats/svg_profiles.py CPP 9124 20` matched all 160 generated profiles. The importer shares rounded arc endpoints and counts separate solid contours independently of holes. Library inspection can fall back to usvg. In `oracle/formats/corpus.py CPP svg`, 1,036 of 1,419 shipped SVGs matched at 6e4d0519, 380 differed and both readers rejected three. This comparison does not measure strict CLI acceptance. Overlapping stroke joins, self-intersections and nested contours still have unresolved cases. Curved surface refinement, spline splitting and shape healing remain incomplete. See `oracle/occt/{compare,arcs}.py` and `oracle/formats/{svg,corpus,solids}.py`.

The CLI imports triangle geometry from GLB, glTF 2.0 with embedded or relative buffers, and ASCII and binary FBX 7 hierarchies. GLB and glTF imports support indexed and unindexed triangle strips and fans, skip loose lines and points, and drop incomplete triangles and triangles with invalid indices. Compare complete geometry, texture samples and palette results with `python3 oracle/formats/gltf_modes.py CPP RUST` using the format oracle and `project_replay`. Run `python3 oracle/formats/gltf_sparse.py CPP RUST` for packed sparse positions, texture coordinates and indices with and without base data. Interleaved sparse bases remain unsupported. To bound expansion, the importer rejects more than 128 MiB of distinct expanded sparse accessors per file. Integer texture coordinates follow the pinned Assimp byte-copy behavior, including normalized streams. Compare texture samples and painted meshes with `python3 oracle/formats/gltf_uv.py CPP RUST`. Weighted morphs use the static base mesh as in Orca. Run `python3 oracle/formats/gltf_morph.py CPP RUST` for mesh and node weights. Run `python3 oracle/formats/gltf_malformed.py CPP RUST ASSIMP/test/models/glTF2` for typed material fields, truncated arrays and invalid indices. Compare CLI reports, error streams, logs and binary STL with `bash oracle/cli/gltf.sh target/release/orca-slicer`. Compare material references, missing texture fallback and broken links with `python3 oracle/formats/gltf_materials.py CPP RUST`. Compare linked glTF and FBX texture paths, escaped names, ambiguous case matches and local basename fallback with `python3 oracle/formats/scene_paths.py CPP RUST`. For OBJ, use `python3 oracle/formats/obj_paths.py CPP RUST` to check portable separators and case matching without URI or basename fallback. Across 47 files in Assimp’s glTF2 test directory, geometry, sampling and painting matched in 138 of 141 comparisons. All three differences are the nonfinite box described in DECISIONS.md. For static import of joint-bound meshes, compare `python3 oracle/formats/gltf_skin.py CPP RUST`. Repeated placements share identical absolute transforms. The final vertex transform uses the original identity threshold. Check glTF and FBX boundaries with `python3 oracle/formats/scene_identity.py CPP RUST`. Compare original mesh and transformed copy order with `python3 oracle/formats/gltf_instances.py CPP RUST`. For static FBX skin and blend shape imports, run `python3 oracle/formats/fbx_deformers.py CPP RUST`. Use `python3 oracle/formats/fbx_axes.py CPP RUST ASSIMP/test/models/FBX` with the pinned Assimp source to compare 19 real files (including one rejected file) and all 48 signed axis permutations. Check sampled colors and paint with `python3 oracle/formats/fbx_paint.py CPP RUST ASSIMP/test/models/FBX`. FBX resolves linked video content in ASCII and binary files, including separately padded base64 fragments. Missing images use the material color. For FBX geometry reused across model nodes, check placement order and material ownership with `python3 oracle/formats/fbx_instances.py CPP RUST`. Scene sampling resolves PNG and JPEG images and diffuse colours. The library can pass those samples to the painted-filament palette. CLI import leaves geometry unpainted as upstream. FBX rotation orders, pre/post rotations, rotation and scaling pivots and offsets use the reference matrix order. Run `python3 oracle/formats/fbx_transforms.py CPP RUST` with the executable built by `oracle/formats/build.sh` and the `project_replay` example. The comparison covers nested transforms and mesh-only geometric transforms with inverse nodes before children. FBX polygons use Assimp's transformed winding, quad diagonal and projected ear order and preserve material and UV indexing. Compare with `python3 oracle/formats/fbx_polygons.py CPP RUST`. Deformation, skins and morphs remain open. See `oracle/formats/{scene,scenes,materials}.py`. The CLI refuses STEP and STP with exit 250 like upstream. The STEP library supports named compounds, assemblies, open shells, planar trims, full cylinders, conical bands, spheres, ring tori and single-span biquadratic patches with straight boundaries. Generated solids matched 24/24 and coarse or split imports matched 72/72. General spline trims and healing are incomplete. Three of five reference STEP files match the upstream STEP loader, including the tetrahedron and named boxes. Unsupported surface entities are rejected by name. Library inspection still falls back to stepmesh for unsupported files. The tilted cone gives 760 rather than 6,958 facets and the open shell fails. See `oracle/formats/{scene,planar,tessellation,solids,step_options}.py`.

The command line reads the files of PrusaSlicer like those of any other program. The reader made for them (`load_3mf`) is for the window. Unlike the original it refuses vertices that are not numbers. Files that use an XML prefix without declaring it are refused too. So are files whose overlapping parts or repeated model files would grow past fixed limits.

`--export-3mf` takes over the pictures of a project but renders none; the reference renders them only with a display.

`python3 oracle/arrange/contours.py SEED COUNT STEP REPLAY` packs outlines that real command lines produced. The beds are square, round, cut at a corner or notched. Seeds 1 to 3 match 3,600/3,600 requests after summing the placement areas in libnest2d order. Set ORCA_JOBS=1 for serial execution with the same batches.

## Fuzzy skin reproducibility

On x86-64, two runs of the unmodified C++ fuzzy skin sampler on the first input from
`python3 oracle/perimeters/fuzzy.py 42 1` produced 47 and 48 polygon vertices.
`random_value()` seeds a thread-local MT19937 from the random device or a thread ID hash.
Arachne also schedules islands on TBB workers, so fixing the seed alone leaves worker assignment observable.
The fuzzy oracles seed the original sampler with 42 in a temporary translation unit.
The wall oracle limits TBB to one worker. Rust keeps one caller-provided MT19937 across the same input sequence.
Live slices use a thread-local MT19937 initialized from OS randomness with a thread ID hash fallback. Explicitly seeded whole-object replays use the seed plus the layer index for each layer.
Both compare the complete output without a tolerance.

## Project file comparison

Build `oracle/project/main.cpp` with `oracle/reference_program.sh` into `~/.cache/orcaslicer-rs/project/main` and build the release example `project_replay`. Run `python oracle/project/run.py <fresh-scratch-directory> 9517 1200` and repeat with 9518. Odd seeds save split packages. The comparison checks every member name, order and decompressed byte, including production UUIDs. ZIP timestamps and compression are outside that comparison.

The 12 upstream 3MF files and an official CLI export of `20mm_cube.obj` matched on load and on both cross-reads. The dump includes names, transforms, source fields, mesh, paint, config serialization, height data, brim points, cut and assembly data, plate names and locks and custom G-code. It uses float bits for geometry. It does not cover every field or raw config float bits. Both OBJ and STL cube imports and their OBJ, ASCII STL and binary STL exports matched.

The C++ writer iterates a map keyed by object pointers for model settings. It wrote object IDs 4, 7, 33 for OrcaSliced alone and 7, 4, 33 after other files. Rust uses model order. Strict archive comparison still counts these differences. The last run had eight such mismatches in 13 archives, an earlier run nine. All other entries matched and the differing records matched byte for byte when checked individually. With CPUs 0–2 and a virtual memory limit of 8,000,000 KiB, the two seeded BBS load, dump and save batches together took 0.784 s in Rust and 2.465 s in C++. These are whole-process timings including output and filesystem costs.

BBS saves keep imported texture displacement layers and their embedded images with each part, including shared meshes. The archive writer assigns fresh names and rewrites image references. It never loads a texture from the original local filename. The texture panel restores embedded images, active slot and supported layer settings. Edits to depth, projection, tiling, blending, refinement and images enter project history. Unknown JSON properties survive a save. View-projected and model UV layers can be preserved but cannot be baked here. Interactive UV edits, image adjustments, multi-part ownership and malformed-layer diagnostics still need comparison.

Partial coverage includes plate statistics, embedded presets, text and emboss, backup recovery, version and substitution handling, malformed files and strategy combinations. The ZIP file and the sum of selected uncompressed entries each have a limit of 4 GiB minus one byte. The reader accepts up to 16,384 entries. In model files of at least 1 MiB it can read millimetre meshes directly from the numeric rows the writer emits, including all twelve paint channels and face properties. This avoids allocating XML nodes for those rows. The model expansion budget still counts every vertex, face and loaded paint byte on every use. Paint with a truncated split tree is dropped on that face alone, and the CLI logs the triangle number at warning level. A triangle with a leading paint attribute among numeric rows is parsed separately as XML. Other XML layouts still use the XML parser and can hit its four-million-node limit. Restore uses sibling object archives and ignores external paths in origin.txt. Secure content, standalone SVG geometry, STEP, Draco, Assimp and SLA remain outside this unit. The C++ brim importer indexes four values per point without checking for a partial final group. Rust ignores that incomplete point.

### Desktop translations

`oracle/i18n/compare.py RESOURCES CPP RUST` matched 262,223 lookups in
23 release dictionaries against GUI/I18N.hpp, including context and plural
forms. Build catalog.cpp with ORCA_REFERENCE_WX=1 and reference_program.sh,
and the Rust example with `cargo build -p orca-i18n --example catalog`.
Unmatched dynamic messages remain in English. OS locale selection, numeric
formatting and complex-script shaping have not been compared with wxWidgets.

### Plate and G-code thumbnails

Desktop Save and sliced 3MF export render four 512 px views plus the 128 px cover.
The headless Linux CLI retains source pictures. For identical RGBA input
`oracle/thumbnails/compare.py CPP RUST` compares complete PNG, JPG, QOI,
BTT_TFT and COLPIC blocks with the pinned writer. Build CPP from
`oracle/thumbnails/main.cpp` with `oracle/reference_program.sh`, and RUST with
`cargo build --release -p orca-project --example thumb_replay`.
`oracle/thumbnails/projects.py PROGRAM RUST RESOURCES OUTPUT` compares saved
pictures and reports pixel differences. All three pick buffers matched in
the shipped pressure-advance projects. Lit and unlit views still differed when
that was last measured, before the renderer took over the sample grid, edge rule,
clipping and rounding of Mesa. The pictures of a cube in G-code now equal those of
the official window under Mesa's software renderer, see `oracle/thumbnails/cube_*.png`.
Other graphics drivers round in their own way.

### Two windows, one plate

`oracle/gui/twins.py OFFICIAL OURS PROFILES MODEL OUT SEED COUNT JOBS` picks printers at random, slices a model in
the windows of both programs and compares the G-code, its settings and its decoded pictures. For four
chosen printers and the 24 of the seeds 11 to 13 the moves and settings were equal in 24 of 28. Of the other four, the two sizes
of the FELIX Food Switch and the E3NG v1.2S - 0.5 nozzle are equal since then, and the Dremel 3D45 gives no G-code in
either window.

Custom G-code sees the retraction of the filament in the original only until something changes the settings of the
plate again, so its text depends on what was edited in between. Ours follows it for a plate that is sliced as loaded.
After an edit of a setting the original can print the retraction of the printer there.

### Toolpaths as OBJ

Export toolpaths as OBJ writes the visible extrusions and a material file. `oracle/gcode_viewer/compare.py ORACLE SEED COUNT`
compares both files with the original's exporter for every plate below 20,000 path vertices, along with the preview data.
As in the original, a view that starts inside a path refers to vertices that do not exist.

### Home and Project

Home opens recent projects with embedded covers. Project edits model details
and attachments. Multi-device uses local printers and tasks when enabled.
Cloud task history and the embedded web views are absent. Build the reference
probe with `oracle/reference_program.sh oracle/gui/pages.cpp /tmp/pages-ref`
and run `ORCA_PAGES_REF=/tmp/pages-ref cargo test --release -p orca-gui project_details_and_auxiliaries`
to compare every uncompressed file in the edited cube project.

### Desktop notifications

The notification stack displays slice progress, validation links and export
actions. Help opens the Daily Tips from the release data, which also fold under the slicing progress. Run the desktop flow with
`ORCA_GUI_HINT=1` to inspect a hint. Linux eject and external links have not
been exercised. Object and layer links from plain CLI warnings require an
object name or layer number in the text.

### Bambu Device

LAN media accepts camera frames, lists and transfers storage files, deletes selected items and submits a stored plate. The camera menu sets recording and resolution and can show an MJPEG stream or picture of the user's own camera; web pages as a camera, Go Live and the virtual camera are open. Camera decoding from the proprietary stream and hardware testing remain open.

Select Printer listens for Bambu announcements on UDP 2021 and 1990. Select a discovered printer or use Add printer by IP, then enter the serial number and LAN access code shown on the printer. Saved entries appear in the same picker. Select the matching Prepare printer preset for printing from a manual entry.

The LAN worker authenticates over MQTT TLS, subscribes to reports and requests a full status after connecting. Network loss triggers reconnect with backoff. The first connection trusts the TLS certificate that the printer shows and keeps it once the printer has accepted the access code. If the certificate changes, verify the printer independently before removing the corresponding `bambu-lan/<serial>.der` from the application data directory and pairing again. Access codes are written after MQTT authentication in per-printer files with mode 0600 on Unix. A rejected access code requires another Connect from the picker. Firmware replies that identify a missing signature or authorization show Developer Mode guidance.

The Print dialog offers Send only and Print. The worker uploads the sliced 3MF over implicit FTPS with a protected passive data connection and TLS session reuse. It shows byte progress and supports canceling an active upload. Print also sends the mapped plate request and waits for a printer reply. Multi-device can select up to six connected printers and send the current plate in batches. Cloud queues remain open.

Run `cargo test --release -p orca-device --test bambu_lan` for the loopback SSDP, MQTT and FTPS fixture (Python 3 and OpenSSL). It checks discovery, authentication, snapshots, keepalive, reconnect, certificate changes, byte equality, passive TLS reuse, send only, cancellation, the print request and firmware rejection. With the release binary and resources, run `ORCA_GUI_BAMBU_LAN=1 python3 oracle/gui/flow.py OUTPUT` in an isolated Linux network namespace with loopback enabled. The fixture listens on the standard ports. Physical printer verification remains open.

The LAN monitor exposes print options, AMS drying, part skipping for jobs submitted from the local sliced package, and firmware versions and updates. The headless device oracle matched 418 sequences with seed 61219 and count 32, including option packets and bitfields, drying status and blockers, skip limits and stop behavior, and firmware commands and progress. Run the desktop path with `ORCA_GUI_DIALOGS=1 python3 oracle/gui/flow.py OUTPUT`. Printer-side package retrieval, cloud release notes, and physical hardware remain open.

Print opens the Send print job dialog. It maps only the filaments of the plate, offers the external spool, keeps the printing options per printer model and shows the messages of `SelectMachineDialog::update_show_status` and `PrePrintChecker` in status order. An error keeps the job from being sent. A nozzle that differs from the sliced one needs a confirmation. `python3 oracle/device/preprint.py` checks that each message exists in the original source. `ORCA_GUI_DEVICE=1` on the desktop flow refuses a job for a wrong nozzle, read-only storage and a busy printer, then sends it after the confirmation. The final confirmation checks for distinct filament IDs on a shared external spool, mismatched external material, different printer models, filament cautions, nozzle hardness and timelapse warnings. File > Print all sends the completed Slice all archive in one LAN submission, starting on the selected plate. The send dialog blocks models without the firmware-specific all-plate capability and uses the active plate’s filament mapping and print options. `ORCA_GUI_PRINT_ALL=1` sends two plates to a loopback A2L, checks both archived toolpaths byte for byte, and verifies that read-only storage blocks the job. Combining independently sliced plates and support in the native networking plug-in remain open. Rack printers request a new nozzle mapping when the relevant inputs change. The dialog displays the mapped heads and rack hotends and lets the user override matching hotends for a static assignment. `ORCA_GUI_RACK=1` verifies the H2C request, changes the returned R1 mapping to the mounted nozzle and checks the job payload. For firmware that reports external change assist, `ORCA_GUI_EXTERNAL_ASSIST=1` verifies two filaments on one spool and the pause-for-change flag. The dynamic rack path and unknown AMS trays still need window verification. The checks have not run against a physical printer.

Print Options follows the reported capabilities and printer model. Models with Safety Options and door detection move the door controls to that dialog. Idle Heating Protection requires firmware support and is unavailable during heating maintenance. The `ORCA_GUI_SAFETY=1` desktop flow checks the door and idle heating commands against a loopback printer. The printer parts editor and physical device verification remain open.

The local-job Skip Objects canvas supports zoom, pan, selection by pick image or list, and confirmation of skip or stop. The loopback `ORCA_GUI_DIALOGS=1` flow checks the selected ID in the printer command. Loading pick data from printers for jobs started elsewhere remains open.

Print plate shows Suggested rearrangement when the mapped AMS slots on a filament track switch can save time. `python3 oracle/gui/ams_position.py ORACLE` builds the pinned C++ oracle. `ORCA_AMS_POSITION_ORACLE=ORACLE cargo test --release -p orca-gui reference_inlet_advice -- --nocapture` compares 256 inlet-placement and timing cases at seed 771. The GUI reads nozzle-to-extruder assignments from the sliced plate and matches trays by project filament ID. Preload is disabled as in SelectMachine.cpp. With the same oracle, `ORCA_AMS_POSITION_ORACLE=ORACLE cargo test -p orca-toolorder --test transport -- --nocapture` compares actual and sliced times on 512 sequences with independent inlets, shared extruders and mixed preload flags (seed 827). The grouping scorer retains its fixed-assignment optimization. Native AMS artwork, window parity and verification on physical devices remain open.

The LAN Device page supports selecting attached printers, ten-step fan controls with legacy and new protocol packets, air duct mode and filter, AMS preferences and firmware selection, and legacy single-tray extrusion calibration. The device replay matched 429/429 sequences with seed 47105 and count 32, including eleven fan, AMS and legacy calibration packet sequences from extracted C++ methods. The Device window can be replayed with `ORCA_GUI_DEVICE=1 ORCA_GUI_DEVICE_CONTROLS=1 python3 oracle/gui/flow.py OUTPUT`. Cloud binding, model-specific calibration illustrations, and physical printer verification remain open.

The Status page moves X and Y by 1 or 10 mm, moves the bed (Z on a bed-slinger), homes, and extrudes or retracts 10 mm with the upstream commands, the recenter dialog for unhomed axes and the warning for a nozzle below 170 °C. `motion_buttons_publish_upstream_commands` checks the packets on a loopback server. The round XY pad and the pictures are a button grid.

The desktop calibration slicer reports the print stages and accepts Cancel between stages. A stage already in progress can finish before cancellation takes effect. A cancelled result cannot replace the preview. Calibration includes manual project dialogs, X1 single-tray automatic calibration and pressure advance history over LAN. Multi-tray and dual nozzle wizard flows are open.

Device includes temperature, fan, light, extrusion and speed controls, firmware, rack readings and session history. An optional LAN agent handles bed settings and media lists. Firmware installation and dynamic nozzle assignment remain open.

An injected LAN session supports status, temperatures, fans, local HMS,
pause/resume, stop and mapped printing. The shared inventory feeds slot
cards, material editing, load/unload, sync and the 24-colour picker.
Track-switch loading, drying controls and the vendor colour catalogue remain open.
Dual-nozzle hardware verification remains open. With release resources
and the release CLI, build `cargo build --release -p orca-gui --example lan_monitor`
and run `ORCA_GUI_DEVICE=1 python3 oracle/gui/flow.py /tmp/orca-screens`
for the Xvfb loopback flow. The example talks only to 127.0.0.1.

### Moonraker Device (partial)

Saved Moonraker physical printers open live status on Device, including temperatures,
progress and populated or empty filament slots. The LAN agent subscribes over
WebSocket, reads lane data, Happy Hare or CFS (Snapmaker uses its own slot and NFC
data), uploads the selected plate and sends Moonraker start, pause, resume and stop
requests. The C++ status-payload oracle matched 257 cases with seed 255, excluding
the live timestamp. Run `ORCA_GUI_MOONRAKER=1 python3 oracle/gui/flow.py SCREENSHOTS`
with the release CLI and resources to exercise the loopback window.
Qidi and Creality agent-specific behavior, binding and discovery callbacks, the
remaining upstream connection lifecycle scenarios and printer hardware are open.
TLS uses the configured CA or default trust roots.

### Desktop settings (partial)

`oracle/app_config/compare.py CPP RUST` uses the presets replay programs.
Nine configurations matched byte for byte in both read/write orders on Linux.
`preferences.py REFERENCE` extracts the Preferences rows from the pinned source.
`window.py PROGRAM CUBE OUTPUT` exercises second launch, history and recovery under Xvfb.
The View menu saves projection, Auto Perspective, object labels and collision
overlays. Confirmed quit and New discard the current recovery copy. Cancel
and unresolved crash recovery retain it.
Several preferences only persist values. The plug-in, network test, benchmark,
CAD controls, native association dialogs and all platform defaults are incomplete.

### Preset dialogs (partial)

On first launch, a confirmed colour import waits for the wizard to install a printer before adding filaments. Test with `ORCA_PRESET_RESOURCES=/path/to/release/resources cargo test -p orca-gui --lib first_launch_import` to include printer setup, exact colours and Undo. Without packaged profiles the test checks that the pending import survives confirmation.

File imports and exports local profiles. Presets beside Setup Wizard creates
printers, nozzles and filaments, compares settings, selects colours and maps
an AMS report. Run `ORCA_GUI_PRESETS=1 python3 oracle/gui/flow.py OUTPUT`
under the same conditions as the desktop flow. Set `ORCA_PRESETS_ORACLE` to
the compiled presets oracle and `ORCA_PRESET_RESOURCES` to release resources
for the GUI cross-read and restart tests. The full template catalogue,
official colour catalogue, gradient editing details and multi-extruder AMS are open.
The filament picker reads up to 24 favourites. Saving the current preview moves
the exact ordered RGBA selection to the front and retains 16 entries. The original
preview restores the opening selection. Cancel keeps saved favourites and the
palette sidebar preferences in `color_picker_ui`. Palette searches match words
across translated and English names, codes and hex colours. Solid palette choices
preserve opacity on the active stop. The search field remains visible in the
expanded sidebar and palette names use tooltips in the native grid. Exercise
this with `ORCA_GUI_COLOR=1 python3 oracle/gui/flow.py OUTPUT`. Native slider
layout, the extra save button and right-click deletion differ from the web dialog.
Prepare can create, edit and remove mixed slots from the Mixed Filament section.
Open Decompose Color from a physical filament action menu. Custom G-code fields share a searchable placeholder tree with
names, types, explanations and insertion at the text cursor. Run `oracle/gui/flow.py OUTPUT` with
`ORCA_GUI_MIXED`, `ORCA_GUI_DECOMPOSE` or `ORCA_GUI_GCODE_EDITOR` set to 1.
The headless C++ comparison matched 500 recipes exactly (seed 42), and
`oracle/gui/placeholders.py` compares 216 built-in and contextual entries with
the definitions compiled into the original.
Native gradient tangent handles and end-to-end standard filament provisioning remain
uncovered.

The desktop now migrates legacy INI and Flatpak data, writes rotating logs,
shows About and system information, and supports explicit Linux desktop
integration and Windows per-user associations. Native Windows registration
and macOS defaults still need on-device verification. The Linux
`oracle/app_config/malformed.py CPP RUST` probe covers typed and unknown sections.

Help → Plugins lists and filters local Python packages, installs PEP 723 scripts
and pure Python wheels, and offers activation, reload, settings and uninstall.
Wheels are checked before import and run directly from the archive. On activation
the user explicitly trusts the worker for this session. Saved OrcaSlicer grants
are displayed with validation. Fine-grained enforcement, startup auto-load,
cloud recovery, custom configuration pages and additional capability types remain
open. The local single-window check is `ORCA_GUI_PLUGINS=1 python3 oracle/gui/flow.py OUTPUT`.
Run `python3 oracle/plugins/check.py REFERENCE` for the Echo and Duo fixtures.
Prepare supports direct simplify counts, height-range triangle splitting and a
primary-button Enforce/Block choice. GUI tests reopen a canvas-painted 3MF and
check engraving and undo.
Cut supports mixed connector sets, plane clicks and rejection of overlapping,
out-of-bounds and out-of-contour placements. The placement replay covers
upright plugs on a cube. Rotated cuts and holes have Rust regressions.

Right-click in Planar Cut switches a split part between the two output groups.
Reset parts returns to the plane cut. Connector and groove modes use their own cuts.

Paint section view clips with a camera-aligned plane. Reset direction follows
the new camera orientation. Caps use the sliced contours with negative holes.

Text supports multiline TrueType/CFF outlines, 3MF text edits and top-down
surface projection. Projection samples a subdivided extrusion and does not
reproduce the reference surface triangulation or per-glyph placement.

The displacement brush edits eight separate masks with per-slot PNG, blend,
projection and tone settings. Apply bakes loaded layers in a single edit.
The UI uses classic displacement. Adaptive splitting and model UV / colour
sampling are available in the kernel, with v2 and LSCM still incomplete.

With "by object" the Prepare view outlines the room around each object: filled after an edit that makes the plate unprintable, as lines while objects are dragged, with a plane at the height that a tall object may have. The outlines of the failed check are the ones `oracle/validate` compares with Print.cpp; the drag preview passes the cases of `test_sequential_clearance.cpp`. Gizmo drags and the preview of a compacted prime tower while dragging are missing.

Subdivision mesh (Lost color) in the object and part menus splits every triangle in four with libigl's Loop rules, warns above a million faces and is greyed for meshes with open edges. `oracle/smooth/compare.py ORACLE` matched every vertex bit and triangle of 509 closed STL meshes (seed 7071, 300 random and the reference's own); 86 open meshes are left out, as the menu is greyed for them.

STL and Draco export take negative parts away as `Plater::export_stl` does, and say so when only the positive parts could be kept. `oracle/export_stl/compare.py ORACLE target/release/examples/export_replay WORK` matches the STL bytes in 12 of 16 cases, and the parts joined by the Mesh boolean command in all 16; see DECISIONS.md for the other four. There is no "export selected object" command yet.

Brim ears can be placed and dragged on the Prepare canvas. Release commits
one point move. Multi-point rectangle selection is not implemented.

Prepare runs expensive Apply operations on a worker with progress and cancel.
Painting strokes, feature picking, preview splitting and small plain cuts are
synchronous. Cancellation can wait for a kernel callback.

Measurement replays include mixed arcs and lines and missing side walls.
The editor rejects a plane whose centre is undefined. Branched non-manifold
boundary walks remain incomplete.

Assembly View supports independent instance selection and feature measurements
at the assembled ratio. The exploded preview leaves plate transforms unchanged.

### Setup guide

The guide opens on the first start, from Setup Wizard and from the preset
menu (printers alone, filaments alone). It covers welcome, region, printers
with pictures and search, the filament browser, stealth mode and the plug-in
page, and installs what was chosen as `GuideFrame::apply_config` does.
`cargo test -p orca-gui guide` repeats 480 steps recorded from the original
printer and filament pages (`oracle/guide/pages.mjs` runs them in jsdom).
Checking for new vendors online, editing a custom filament from its list and
the Bambu network plug-in are not available.

### IMEX print modes

Printers with several carriages show the table of print modes, a mode for
each plate, and the warnings before slicing. Prepare draws the zones and copies on the active plate. Hovering over a copy
shows its head and filament. Click a head with multiple mapped slots to change
its filament. Selecting its first slot removes the override. The picker uses
the transformed bounds of each copy in draw order. The plate mode and routing
survive a 3MF save, including mode names with tabs and line breaks. The G-code button for each mode opens the placeholder browser
for `imex_mode_gcode`. Confirming edits updates that mode alone in
`imex_mode_gcodes`.

On Linux the Vivedino Xplorer IDEX 0.4 nozzle with Generic PLA and Generic
PLA Matte matched the original for primary, copy and mirror. Six fixed-clock
reopens of the original cube project with copy or mirror and a missing,
1:1 or 1:2 head assignment matched reports, G-code and decompressed payloads.
A synthetic X1 Carbon with a three-nozzle override used to exercise the GUI
is not a working printer profile. The original crashed when slicing it and
Rust returned -100. No physical printer was tested.

### Embossed Text Fonts

The Text tool loads font families on first use in a worker. Linux uses Fontconfig
for system families and includes the bundled resource fonts. Windows reads installed font files
and registry paths, and macOS scans the standard font directories. Search is
case-insensitive. Visible rows render previews using the entered text. The
picker supports native bold and italic faces, synthetic boldness and skew when
needed, and collection face indices under Advanced.

The style picker uses the original `font` and `font:N` sections of
`OrcaSlicer.conf` for the active style, font descriptor and emboss settings.
It can load, save, save as, rename and remove styles. The project writer
preserves the native descriptor, style name and portable font fields in 3MF.
When a font is unavailable, users see the original warning and can confirm
the suggested substitute or select an installed font.

`oracle/edit/compare.py` with `emboss --installed` matched two C++ runs and
Rust on 3,000 requests across seeds 551 and 4193, including 2,100 installed-font
outlines with seven faces, native bold and italic, synthetic styling and a
nonzero TTC index. The standard emboss comparisons also matched 15,210
requests across seeds 601, 903 and 1919. The Linux window flow
(`ORCA_GUI_EMBOSS_FONTS=1 python3 oracle/gui/flow.py SCREENSHOTS`) exercises
filtering, previews, bold and italic, style persistence across restart and a
nonzero collection face, plus the warning for a missing font. With
`ORCA_GUI_EMBOSS_REFERENCE` set to the C++
`oracle/project/main.cpp` executable, the flow also checks text attributes
after a 3MF round-trip through both applications. The Windows cross-compilation
check passed. Windows and macOS still need runtime comparison. Style thumbnails,
placement from a saved style's rotation and distance, and exact platform defaults
remain open.

### Speed Dial

Space opens the action search with the original's ranking, English hints,
favourites, recent actions, details and wiki links. It lists the settings of
the three tabs, plates, recent projects and the commands of
`NativeCommands.cpp`, and stores its history in the same configuration
section. The replay in `crates/gui/src/dial/tests.rs` holds 40 cases that
`oracle/gui/dial.mjs` recorded from the original page; `ORCA_DIAL_CASES` names
a larger set (4,500 cases agree). `ORCA_GUI_DIAL=1` runs it in the window.
Text and SVG can create an editable object without a selection. The editor
uses the viewport center projected onto the bed, falling back to the bed
centroid. Creation still uses the Rust Apply dialog. The original starts the
creation job before opening its editor. Font defaults, transforms on rotated
objects and exact geometry remain unverified.
Adding Orca String Hell offers the original threshold suggestion when one
top wall is enabled and the threshold is positive. Yes sets the process
threshold to absolute zero. No keeps it. Plug-in actions are not listed yet.
Install Plugin opens the default OrcaCloud Plugin Hub. A custom cloud-agent
URL is still unsupported. Speed Dial opens the existing AMS mapping dialog
from the selected LAN report. When the filament preset has unsaved changes,
Save or Discard continues to the mapping dialog. Cancel keeps the edits.
External spool handling, incomplete slot reports,
the full printer initialization checks and cloud preset sync remain open.
Exporting objects into separate files replaces
slashes in their names, so that a project cannot write outside the chosen
folder as it could in the original.

### Bed shape

"Set …" beside Printable space opens the bed shape dialog: rectangular with
size and origin, circular, or the outline of an STL file, with a custom
texture (PNG or SVG) and model. A shape that differs from the preset and its
parents drops the printer's own bed model, as `Bed3D::detect_type` does.
`ORCA_GUI_BED=1` makes a round plate in the window and reads the saved project.

### CAD

`orca-cad` reads v4 through v6 feature records, writes v6 recipes and handles
recipe history, profile and entity constraints. Records cut mid-field,
interactive SolveSpace and automatic endpoint welding remain open. Build
`oracle/reference_program.sh oracle/cad/main.cpp /tmp/cad-ref` and
`cargo build -p orca-cad --example cad_replay`, then run
`python3 oracle/cad/compare.py /tmp/cad-ref target/debug/examples/cad_replay 255 128 ~/.local/share/orcaslicer-rs/reference`.

Extrude handles convex and concave polygons, circles, ordered line/arc loops
and imported regions with holes. Polygon pads support blind, symmetric and
two-sided depths. At 96aa999f, 1,120 generated polygon cases matched OCCT
triangle coordinates and order. In the separate 160-recipe comparison above,
at a6ee7060 all recipe bytes matched but 62 reported volumes differed (largest relative
difference 3.39e-16). Curves use 128 steps per turn for printing. Face
selection and taper remain open. Revolve requires a convex profile clear of its axis. Boxes support
all-edge fillets and four vertical fillets or chamfers. Upright prisms accept a
single bore, including blind, countersunk and counterbored entries. Disjoint
patterns, transforms and mirror copies are available. Boolean fusion, shell,
sweep, loft, arbitrary dress-up, topology tracking, assemblies and the full
constraint solver remain open. The table in crates/cad/tests/document.tsv
indexes 233 upstream tests. Run the document test with --nocapture for the
ported scenarios (54 at this revision, some cover a subset of sections).
The C++ comparison includes volume and archive checks for feature chains.

Enable **CAD feature (experimental)** in Preferences and restart to show Design.
Pick a base plane and drag a rectangle, circle, line, quarter arc, ellipse,
hexagon or horizontal slot. Hold Alt to bypass line inference. Constrain
converts a closed profile into connected edges. Pick a line to add a length
or axis constraint and a badge to delete it. Text uses the bundled HarmonyOS
font. SVG uses filled outlines. The fit command frames the selected sketch.
Drag an axis on the body preview to translate the body.
Select a sketch, extrude or revolve it and choose Commit to Plate. Use the
dropdown to send visible bodies as one assembly or as separate objects.
The eye beside each body toggles visibility. A design with just one body
always sends that body. The 3MF retains the recipe including hidden bodies.
Prepare receives a mesh copy. Changes to the recipe do not update earlier
copies. Design's Open and Save As read and write raw recipe files. A 3MF
project with objects carries the recipe at `Metadata/orca_cad.bin`.
Run `ORCA_GUI_DESIGN=1 python3 oracle/gui/flow.py /tmp/design` and
`/tmp/cad-ref /tmp/design/design.bin` for a GUI backup replay. The window has
a planar editor and an isometric body preview. Add ORCA_GUI_DESIGN_SLOT=1
to replay the line-and-arc slot. Open differences include arbitrary arc and
spline editing, font selection, full dimension tools, persistent face picking,
assembly and the upstream 3D viewport. Ellipses are sketch-only.

On Unix, enable Design and set `ORCA_CAD_MCP` to an unused local socket
path (`1` selects `/tmp/orca-cad-mcp.sock`). The JSON-RPC 2.0 protocol uses
one request per line, up to 16 MiB. Use `describe_scene` to read the current
generation and send it with edits. `describe_tools` lists the supported
subset of upstream descriptors. Use `transform` for translation, pivoted rotation
in degrees and optional copying. Omit `body` to select the last body. `mirror` supports new or
replacement bodies. As in the reference, omitting the plane uses XY though
the descriptor lists XZ. `pattern` supports disjoint linear and circular
copies and fuses touching or overlapping rows of axis-aligned boxes along
X or Y. Mirror fusion and more general intersecting patterns remain open.
Compare the 692 box recipes, exact reported volumes and ordered triangle
coordinates with `python3 oracle/cad/patterns.py /tmp/cad-ref target/debug/examples/cad_replay`
after building the reference and `cargo build -p orca-cad --example cad_replay`.
Other
supported calls are `set_variable`,
`set_feature_expr` and sketch begin, add, describe, select,
delete, construction toggling, mirror, offset, cancel and commit.
`sketch_mirror` and `sketch_offset` use explicit entity indices, then the current
selection, then the whole sketch. Offset follows the left side of a chain.
Verify complete recipe records with `python3 oracle/cad/sketch_ops.py /tmp/cad-ref target/debug/examples/cad_replay`.
Geometry support matches the window. Scripted lines, points, arcs and circles use exact endpoint and axis
inference. A single connected chain of 512 diagonal segments exceeds the
original solver's parameter limit and loses its join batch, while 520
separate rectangles keep theirs. The local socket limits a sketch to 4096
entities and 65536 constraints to bound memory for repeated coincident
points. Sketch reports include remaining degrees of freedom for supported
endpoint systems. General nonlinear constraint rank, degeneracies, constraint
conflict reporting and loop diagnostics remain open. Topology queries,
measurement, mass properties, import and remaining actions are unavailable.
Run the Design flow with `ORCA_GUI_MCP=1 ORCA_CAD_REFERENCE=/tmp/cad-ref`
in addition to `ORCA_GUI_DESIGN=1` to exercise the live socket and replay
the resulting project recipe.

The window warns of filaments that resources/info/nozzle_incompatibles.json lists for the chosen
nozzle, in the words of `PartPlate::check_compatible_of_nozzle_and_filament`. The command line says
nothing, as the original's does. A closed warning returns after the next change to the project. Run
`ORCA_GUI_NOZZLE=1 python3 oracle/gui/flow.py OUTPUT`.

"Create Printer/Nozzle" starts, as the original does, with "Create from Template": the chosen
filament templates and the process template of resources/profiles_template become presets of the new
printer, with the process values of `generate_process_presets_data` for its nozzle. "Create Filament"
has no templates in the original either. Open: the original's second page also lists the presets of
the chosen printer with check boxes under "Create Based on Current Printer", and offers to overwrite
presets of the same name. Run `ORCA_GUI_TEMPLATE=1 python3 oracle/gui/flow.py OUTPUT` with the
release resources.

Plate Settings sets the filament print sequence of the first layer and of ranges of other layers, by
dragging one filament onto another, and the 3MF keeps them as the original does. A project saved by
`ORCA_GUI_ORDER=1 python3 oracle/gui/flow.py OUTPUT` (with the release resources) sliced to the
same G-code with the official command line and with ours.

On a printer with two nozzles the Device page has the "Left"/"Right" switch of `StatusPanel`, with
"Switching...", "Switching failed", "Quit" and "Retry". The command matched the original's in
`oracle/device/run.sh` (477/477), and `ORCA_GUI_DEVICE=1 ORCA_GUI_SWITCH=1 python3
oracle/gui/flow.py OUTPUT` changes the nozzle over a loopback printer. No physical printer was tried.

Changed presets are asked about as `UnsavedChangesDialog` does before a new project, another project,
closing and the setup guide, and a dropped project over a filled plate asks what to do with it. Both
were compared side by side with the official program on a Creality K1C, with the messages, notices and
file dialogs of an export; the exported G-code was the same but for its time stamp. File dialogs come
from KDialog or Zenity on Linux and from the system elsewhere; the original uses GTK's own.
