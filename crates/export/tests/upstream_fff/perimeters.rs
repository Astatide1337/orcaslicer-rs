//! OrcaSlicer v2.5.5, tests/fff_print/test_perimeters.cpp.

use super::{DynamicConfig, Print, apply, arranged, mesh_model, plate, set_options, settings};
use orca_geometry::{EndType, Extents, Join, MultiPoint, PathSource, Scale, intersection_pl, offset_lines};
use orca_mesh::IndexedTriangleSet;
use orca_mesh::its_make_cube;
use orca_model::{Model, ModelVolumeType};
use orca_slicer::print::Layer;
use orca_toolpath::ExtrusionEntityCollection;
use orca_toolpath::{ExtrusionEntity, ExtrusionLoop, ExtrusionRole as Role};

fn step_with_ledge() -> IndexedTriangleSet {
    // TestMesh::step in test_helpers.cpp, scaled by (3, 3, 1).
    IndexedTriangleSet::new(
        vec![
            [0., 60., 5.],
            [0., 60., 0.],
            [0., 0., 5.],
            [0., 0., 0.],
            [60., 0., 0.],
            [60., 0., 5.],
            [3., 57., 5.],
            [3., 3., 5.],
            [57., 3., 5.],
            [60., 60., 5.],
            [57., 57., 5.],
            [60., 60., 0.],
            [57., 57., 10.],
            [3., 57., 10.],
            [3., 3., 10.],
            [57., 3., 10.],
        ],
        vec![
            [0, 1, 2],
            [1, 3, 2],
            [3, 4, 5],
            [2, 3, 5],
            [6, 0, 2],
            [6, 2, 7],
            [5, 8, 7],
            [5, 7, 2],
            [9, 10, 8],
            [9, 8, 5],
            [9, 0, 6],
            [9, 6, 10],
            [9, 11, 1],
            [9, 1, 0],
            [3, 1, 11],
            [4, 3, 11],
            [5, 11, 9],
            [5, 4, 11],
            [12, 10, 6],
            [12, 6, 13],
            [6, 7, 14],
            [13, 6, 14],
            [7, 8, 15],
            [14, 7, 15],
            [15, 8, 10],
            [15, 10, 12],
            [12, 13, 14],
            [12, 14, 15],
        ],
    )
    .unwrap()
}

fn base_config(generator: &str) -> DynamicConfig {
    settings(&[
        ("wall_generator", generator),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("wall_loops", "3"),
        ("sparse_infill_density", "15%"),
        ("top_shell_layers", "3"),
        ("bottom_shell_layers", "3"),
        ("top_surface_density", "100%"),
        ("top_surface_expansion", "0"),
        ("only_one_wall_top", "0"),
        ("only_one_wall_first_layer", "0"),
        ("min_width_top_surface", "0"),
        ("gcode_comments", "1"),
    ])
}

fn slice_step(generator: &str, options: &[(&str, &str)]) -> Print {
    let mut config = base_config(generator);
    set_options(&mut config, options);
    let model = arranged(mesh_model(step_with_ledge(), [0.; 3]), &config);
    let mut print = apply(model, config, false);
    plate::process_valid(&mut print, 0).unwrap();
    assert!(!print.objects.is_empty());
    print
}

fn collection_length(collection: &ExtrusionEntityCollection) -> f64 {
    collection.flatten(false).entities.iter().filter_map(|entity| entity.length()).sum()
}

fn slice_lengths(print: &Print) -> (Vec<f64>, Vec<f64>) {
    print.objects[0]
        .layers
        .iter()
        .map(|layer| {
            let walls: f64 = layer.regions.iter().map(|r| collection_length(&r.perimeters)).sum();
            let fills: f64 = layer.regions.iter().map(|r| collection_length(&r.fills)).sum();
            (walls, fills)
        })
        .unzip()
}

fn perimeter_length_at(print: &Print, z: f64) -> f64 {
    print.objects[0]
        .layers
        .iter()
        .find(|layer| (layer.print_z - z).abs() < 1e-4)
        .map_or(0., |layer| layer.regions.iter().map(|region| collection_length(&region.perimeters)).sum())
}

fn max_difference(a: &[f64], b: &[f64]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return -1.;
    }
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0., f64::max)
}

#[test]
fn top_surface_expansion_only_acts_where_there_is_top_fill() {
    for generator in ["classic", "arachne"] {
        for (shells, density, has_top) in [("0", "100%", false), ("3", "0%", false), ("3", "100%", true)] {
            let lengths = |expansion| {
                slice_lengths(&slice_step(
                    generator,
                    &[
                        ("top_shell_layers", shells),
                        ("top_surface_density", density),
                        ("top_surface_expansion", expansion),
                    ],
                ))
            };
            let (off_walls, off_fill) = lengths("0");
            let (on_walls, on_fill) = lengths("2");
            if has_top {
                assert_eq!(off_fill.len(), on_fill.len(), "{generator}");
                assert!(max_difference(&off_fill, &on_fill) > orca_geometry::Scale::Standard.scale(0.5), "{generator}");
            } else {
                assert_eq!(off_walls.len(), on_walls.len(), "{generator}, {shells}, {density}");
                assert!(max_difference(&off_walls, &on_walls).abs() <= 1., "{generator}, {shells}, {density}");
                assert!(max_difference(&off_fill, &on_fill).abs() <= 1., "{generator}, {shells}, {density}");
            }
        }
    }
}

#[test]
fn top_surface_density_does_not_affect_a_slice_without_a_top_shell() {
    for generator in ["classic", "arachne"] {
        let lengths = |density| {
            slice_lengths(&slice_step(
                generator,
                &[("top_shell_layers", "0"), ("only_one_wall_top", "1"), ("top_surface_density", density)],
            ))
        };
        let (solid_walls, solid_fill) = lengths("100%");
        let (no_walls, no_fill) = lengths("0%");
        assert_eq!(solid_walls.len(), no_walls.len(), "{generator}");
        assert!(max_difference(&solid_walls, &no_walls).abs() <= 1., "{generator}");
        assert!(max_difference(&solid_fill, &no_fill).abs() <= 1., "{generator}");
    }
}

#[test]
fn one_wall_on_top_drops_inner_walls_where_top_fill_replaces_them() {
    for generator in ["classic", "arachne"] {
        let length = |one_wall, density, expansion| {
            perimeter_length_at(
                &slice_step(
                    generator,
                    &[
                        ("only_one_wall_top", one_wall),
                        ("top_surface_density", density),
                        ("top_surface_expansion", expansion),
                    ],
                ),
                5.,
            )
        };
        let plain = length("0", "100%", "2");
        let one_wall = length("1", "100%", "2");
        let no_fill = length("1", "0%", "2");
        let no_expansion = length("1", "100%", "0");
        assert!(plain > 0., "{generator}");
        assert!(one_wall < plain, "{generator}: {one_wall} >= {plain}");
        assert!(no_fill > one_wall, "{generator}: {no_fill} <= {one_wall}");
        assert!(no_fill < plain, "{generator}: {no_fill} >= {plain}");
        assert!(no_expansion > one_wall, "{generator}: {no_expansion} <= {one_wall}");
        assert!(no_expansion < plain, "{generator}: {no_expansion} >= {plain}");
    }
}

#[test]
fn one_wall_on_the_first_layer_needs_a_bottom_shell() {
    for generator in ["classic", "arachne"] {
        let length = |one_wall, shells| {
            perimeter_length_at(
                &slice_step(generator, &[("only_one_wall_first_layer", one_wall), ("bottom_shell_layers", shells)]),
                0.2,
            )
        };
        let plain = length("0", "3");
        let one_wall = length("1", "3");
        let plain_no_shell = length("0", "0");
        let one_wall_no_shell = length("1", "0");
        assert!(plain > 0., "{generator}");
        assert!(one_wall < plain, "{generator}: {one_wall} >= {plain}");
        assert!((one_wall_no_shell - plain_no_shell).abs() <= 1., "{generator}");
    }
}

const LEDGE_Z: f64 = 5.;

fn slice_model(model: Model, config: DynamicConfig) -> Print {
    let mut print = apply(model, config, false);
    plate::process_valid(&mut print, 0).unwrap();
    assert!(!print.objects.is_empty());
    print
}

fn base_with_corner_posts(generator: &str) -> Print {
    let mut config = base_config(generator);
    set_options(&mut config, &[("only_one_wall_top", "1"), ("top_surface_expansion", "2")]);
    let mut model = mesh_model(its_make_cube(40., 40., 5.), [0.; 3]);
    for x in [0., 30.] {
        for y in [0., 30.] {
            let mut post = its_make_cube(10., 10., 10.);
            post.translate([x, y, 0.]);
            model.objects[0].add_volume(post, ModelVolumeType::ModelPart);
        }
    }
    slice_model(model, config)
}

fn layer_at(print: &Print, z: f64) -> &Layer {
    print.objects[0].layers.iter().find(|layer| (layer.print_z - z).abs() < 1e-4).unwrap()
}

fn role_length(layer: &Layer, role: Role) -> f64 {
    let length: f64 = layer
        .regions
        .iter()
        .flat_map(|region| {
            let collection = if role.is_perimeter() { &region.perimeters } else { &region.fills };
            collection.flatten(false).entities.into_iter()
        })
        .filter(|entity| entity.role() == role)
        .filter_map(|entity| entity.length())
        .sum();
    length * Scale::Standard.factor()
}

fn inner_wall_length_inside(layer: &Layer, area: &impl PathSource) -> f64 {
    let length: f64 = layer
        .regions
        .iter()
        .flat_map(|region| region.perimeters.flatten(false).entities)
        .filter(|entity| entity.role() == Role::Perimeter)
        .filter_map(|entity| entity.as_polyline())
        .flat_map(|line| intersection_pl(&line, area))
        .map(|line| line.length())
        .sum();
    length * Scale::Standard.factor()
}

fn inner_wall_over_top_fill(layer: &Layer) -> f64 {
    let mut length = 0.;
    for region in &layer.regions {
        let fills = region.fills.flatten(false);
        let covered: Vec<_> = fills
            .entities
            .iter()
            .filter(|e| e.role() == Role::TopSolidInfill)
            .flat_map(|e| e.paths())
            .flat_map(|path| {
                offset_lines(
                    &path.polyline.to_polyline(),
                    Scale::Standard.scale(f64::from(path.width / 2.)) as f32,
                    Join::SQUARE,
                    EndType::Butt,
                    0.,
                )
            })
            .collect();
        if covered.is_empty() {
            continue;
        }
        for entity in region.perimeters.flatten(false).entities {
            if entity.role() == Role::Perimeter
                && let Some(line) = entity.as_polyline()
            {
                length += intersection_pl(&line, &covered).iter().map(|line| line.length()).sum::<f64>();
            }
        }
    }
    length * Scale::Standard.factor()
}

#[test]
fn top_fill_stays_clear_of_walls_that_cross_it_between_vertices() {
    for generator in ["classic", "arachne"] {
        let print = base_with_corner_posts(generator);
        let ledge = layer_at(&print, LEDGE_Z);
        let below = layer_at(&print, LEDGE_Z - 0.2);
        assert!(role_length(ledge, Role::TopSolidInfill) > 0., "{generator}");
        assert!(role_length(below, Role::Perimeter) > 0., "{generator}");
        let overlap = inner_wall_over_top_fill(ledge);
        assert!(overlap < 1., "{generator}: {overlap}");
    }
}

#[test]
fn arachne_retains_inner_walls_under_the_geometry_that_keeps_rising() {
    let print = base_with_corner_posts("arachne");
    let layers = &print.objects[0].layers;
    let ledge = layers.iter().position(|layer| (layer.print_z - LEDGE_Z).abs() < 1e-4).unwrap();
    let above = layers.get(ledge + 1).unwrap();
    let inside = inner_wall_length_inside(&layers[ledge], &above.lslices);
    assert!(inside > 0.5 * 4. * 2. * 2. * 10., "{inside}");
}

#[test]
fn top_fill_stays_clear_of_the_inner_wall_beside_the_outer_wall() {
    for generator in ["classic", "arachne"] {
        let print = slice_step(
            generator,
            &[("only_one_wall_top", "1"), ("top_surface_expansion", "2"), ("precise_outer_wall", "0")],
        );
        let ledge = layer_at(&print, LEDGE_Z);
        assert!(role_length(ledge, Role::TopSolidInfill) > 0., "{generator}");
        let overlap = inner_wall_over_top_fill(ledge);
        assert!(overlap < 1., "{generator}: {overlap}");
    }
}

#[test]
fn only_one_wall_on_top_preserves_narrow_walls_away_from_the_top_surface() {
    let mut model = mesh_model(its_make_cube(20., 30., 10.), [0.; 3]);
    let mut tab = its_make_cube(20., 8.5, 5.);
    tab.translate([0., -8., 0.]);
    model.objects[0].add_volume(tab, ModelVolumeType::ModelPart);
    let width = 1.186;
    let mut bore = its_make_cube(20. - 2. * width, 30. - 2. * width, 12.);
    bore.translate([width as f32, width as f32, -1.]);
    model.objects[0].add_volume(bore, ModelVolumeType::NegativeVolume);

    for expansion in ["0", "2"] {
        let layer_lengths = |one_wall| {
            let mut config = base_config("arachne");
            set_options(
                &mut config,
                &[
                    ("wall_loops", "2"),
                    ("nozzle_diameter", "0.4"),
                    ("line_width", "0.42"),
                    ("outer_wall_line_width", "0.42"),
                    ("inner_wall_line_width", "0.45"),
                    ("min_bead_width", "85%"),
                    ("precise_outer_wall", "1"),
                    ("wall_sequence", "inner wall/outer wall"),
                    ("only_one_wall_top", one_wall),
                    ("top_surface_expansion", expansion),
                ],
            );
            let print = slice_model(model.clone(), config);
            let walls = perimeter_length_at(&print, LEDGE_Z);
            let far =
                print.objects[0].layers.iter().find(|layer| (layer.print_z - LEDGE_Z).abs() <= orca_geometry::EPSILON);
            let far = far.map_or(0., |layer| {
                let mut band = layer.lslices.extents();
                band.min.y = band.max.y - Scale::Standard.scaled(3.);
                let lines: Vec<_> = layer
                    .regions
                    .iter()
                    .flat_map(|region| region.perimeters.flatten(false).entities)
                    .flat_map(|entity| {
                        entity
                            .paths()
                            .iter()
                            .filter(|path| path.role == Role::Perimeter)
                            .map(|path| path.polyline.to_polyline())
                            .collect::<Vec<_>>()
                    })
                    .collect();
                intersection_pl(&lines, &band.polygon()).iter().map(|line| line.length()).sum::<f64>()
                    * Scale::Standard.factor()
            });
            (walls, far)
        };
        let (plain, far_plain) = layer_lengths("0");
        let (one_wall, far_one_wall) = layer_lengths("1");
        assert!(far_plain > 10., "{expansion}: {far_plain}");
        assert!(one_wall < plain, "{expansion}: {one_wall} >= {plain}");
        assert!((far_one_wall - far_plain).abs() <= 1., "{expansion}: {far_one_wall} vs {far_plain}");
    }
}

const CAVITY_CEILING_Z: f64 = 6.2;

fn unsupported_walls_config(generator: &str, last: &str) -> DynamicConfig {
    settings(&[
        ("wall_generator", generator),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("wall_loops", "3"),
        ("detect_overhang_wall", "1"),
        ("wall_sequence", "outer wall/inner wall"),
        ("is_infill_first", "0"),
        ("sparse_infill_density", "15%"),
        ("unsupported_wall_last", last),
        ("gcode_comments", "1"),
    ])
}

fn flared_cone(config: DynamicConfig) -> Print {
    let mut cone = orca_mesh::its_make_cone(20., 4., 2. * std::f64::consts::PI / 180.);
    cone.transform(
        orca_geometry::Transformation { matrix: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., -1., 4.]] },
        true,
    );
    slice_model(arranged(mesh_model(cone, [0.; 3]), &config), config)
}

fn box_over_cavity(config: DynamicConfig) -> Print {
    let mut model = mesh_model(its_make_cube(30., 30., 8.), [0.; 3]);
    for (size, at) in [([20., 20., 4.], [5., 5., 2.]), ([4., 4., 6.], [13., 13., 5.])] {
        let mut hole = its_make_cube(size[0], size[1], size[2]);
        hole.translate(at);
        model.objects[0].add_volume(hole, ModelVolumeType::NegativeVolume);
    }
    slice_model(model, config)
}

fn wall_islands(layer: &Layer) -> impl Iterator<Item = impl Iterator<Item = &ExtrusionLoop>> {
    layer.regions.iter().flat_map(|region| &region.perimeters.entities).map(|island| {
        let ExtrusionEntity::Collection(island) = island else { panic!("expected a wall island") };
        island.entities.iter().filter_map(|entity| match entity {
            ExtrusionEntity::Loop(wall) => Some(wall),
            _ => None,
        })
    })
}

fn unsupported_loop(wall: &ExtrusionLoop) -> bool {
    !wall.paths.is_empty() && wall.paths.iter().all(|path| path.role == Role::OverhangPerimeter)
}

#[test]
fn unsupported_wall_loops_print_after_walls_that_anchor_them() {
    for generator in ["classic", "arachne"] {
        let on = flared_cone(unsupported_walls_config(generator, "1"));
        let off = flared_cone(unsupported_walls_config(generator, "0"));
        let unsupported = |print: &Print| {
            print.objects[0]
                .layers
                .iter()
                .flat_map(wall_islands)
                .flatten()
                .filter(|wall| unsupported_loop(wall))
                .count()
        };
        let supported_last = |print: &Print| {
            print.objects[0]
                .layers
                .iter()
                .flat_map(wall_islands)
                .map(|mut island| {
                    let mut seen_unsupported = false;
                    island.any(|wall| {
                        if unsupported_loop(wall) {
                            seen_unsupported = true;
                            false
                        } else {
                            seen_unsupported
                        }
                    })
                })
                .filter(|&supported_last| supported_last)
                .count()
        };
        assert!(unsupported(&on) > 0, "{generator}");
        assert_eq!(supported_last(&on), 0, "{generator}");
        for island in on.objects[0].layers.iter().flat_map(wall_islands) {
            let mut previous = i32::MAX;
            for wall in island.filter(|wall| unsupported_loop(wall)) {
                assert!(wall.inset_idx <= previous, "{generator}");
                previous = wall.inset_idx;
            }
        }
        assert_eq!(unsupported(&off), unsupported(&on), "{generator}");
        assert!(supported_last(&off) > 0, "{generator}");
    }
}

#[test]
fn unsupported_wall_loops_beyond_the_previous_layer_wait_for_infill() {
    let counts = |layers: &[Layer], z: Option<f64>| {
        layers
            .iter()
            .filter(|layer| z.is_none_or(|z| (layer.print_z - z).abs() <= orca_geometry::EPSILON))
            .flat_map(wall_islands)
            .flatten()
            .filter(|wall| unsupported_loop(wall))
            .fold((0, 0), |(all, held), wall| (all + 1, held + usize::from(wall.print_after_infill)))
    };
    for generator in ["classic", "arachne"] {
        let on = box_over_cavity(unsupported_walls_config(generator, "1"));
        let (hole, held) = counts(&on.objects[0].layers, Some(CAVITY_CEILING_Z));
        assert!(hole > 0, "{generator}");
        assert_eq!(held, hole, "{generator}");
        let cone = flared_cone(unsupported_walls_config(generator, "1"));
        let (loops, held) = counts(&cone.objects[0].layers, None);
        assert!(loops > 0, "{generator}");
        assert_eq!(held, 0, "{generator}");
        let off = box_over_cavity(unsupported_walls_config(generator, "0"));
        assert_eq!(counts(&off.objects[0].layers, Some(CAVITY_CEILING_Z)), (hole, 0), "{generator}");
    }
}

#[test]
fn walls_held_for_infill_follow_it_in_gcode() {
    use orca_gcode::{Axis, GCodeReader};
    for generator in ["classic", "arachne"] {
        for (option, expected) in
            [("1", &["perimeter", "infill", "perimeter"][..]), ("0", &["perimeter", "infill"][..])]
        {
            let mut print = box_over_cavity(unsupported_walls_config(generator, option));
            let gcode = super::process_and_export(&mut print).gcode;
            let mut layer = String::new();
            GCodeReader::new(&print.settings.config).parse_buffer(&gcode, |reader, line| {
                if (f64::from(reader.position[Axis::Z as usize]) - CAVITY_CEILING_Z).abs() < orca_geometry::EPSILON {
                    layer.push_str(&line.raw);
                    layer.push('\n');
                }
            });
            assert!(!layer.is_empty(), "{generator}, {option}");
            let mut roles = Vec::new();
            GCodeReader::new(&print.settings.config).parse_buffer(&layer, |reader, line| {
                if line.extruding(reader)
                    && let Some(role) = ["perimeter", "infill"].into_iter().find(|role| line.comment().contains(role))
                    && roles.last().copied() != Some(role)
                {
                    roles.push(role);
                }
            });
            assert_eq!(roles, expected, "{generator}, {option}");
        }
    }
}

#[test]
fn unprintably_thin_lower_layer_slivers_do_not_support_the_wall_above() {
    for generator in ["classic", "arachne"] {
        for thin in ["1", "0"] {
            let overhang = |rib_width| {
                let config = settings(&[
                    ("wall_generator", generator),
                    ("layer_height", "0.2"),
                    ("initial_layer_print_height", "0.2"),
                    ("nozzle_diameter", "0.4"),
                    ("outer_wall_line_width", "0.42"),
                    ("inner_wall_line_width", "0.45"),
                    ("wall_loops", "2"),
                    ("detect_overhang_wall", "1"),
                    ("detect_thin_wall", thin),
                    ("min_feature_size", "25%"),
                    ("raft_layers", "0"),
                    ("extra_perimeters_on_overhangs", "0"),
                    ("overhang_reverse", "0"),
                    ("only_one_wall_top", "0"),
                    ("only_one_wall_first_layer", "0"),
                    ("unsupported_wall_last", "0"),
                    ("sparse_infill_density", "15%"),
                ]);
                let mut model = mesh_model(its_make_cube(4., 5., 6.), [0.; 3]);
                if rib_width > 0. {
                    let mut rib = its_make_cube(20., rib_width, 5.);
                    rib.translate([4., 0., 0.]);
                    model.objects[0].add_volume(rib, ModelVolumeType::ModelPart);
                }
                let mut slab = its_make_cube(20., 5., 1.);
                slab.translate([4., 0., 5.]);
                model.objects[0].add_volume(slab, ModelVolumeType::ModelPart);
                let print = slice_model(model, config);
                print.objects[0]
                    .layers
                    .iter()
                    .filter(|layer| (layer.print_z - 5.2).abs() <= orca_geometry::EPSILON)
                    .flat_map(|layer| &layer.regions)
                    .map(|region| {
                        region
                            .perimeters
                            .flatten(false)
                            .entities
                            .iter()
                            .flat_map(|entity| entity.paths())
                            .filter(|path| path.role == Role::OverhangPerimeter)
                            .map(|path| path.length())
                            .sum::<f64>()
                    })
                    .sum::<f64>()
            };
            let scale = Scale::Standard;
            let no_rib = overhang(0.);
            let thin_rib = overhang(0.08);
            let wide_rib = overhang(0.3);
            assert!(no_rib > scale.scale(30.), "{generator}, thin={thin}: {no_rib}");
            assert!((thin_rib - no_rib).abs() <= scale.scale(1.), "{generator}, thin={thin}: {thin_rib} vs {no_rib}");
            assert!(wide_rib < no_rib - scale.scale(15.), "{generator}, thin={thin}: {wide_rib} vs {no_rib}");
        }
    }
}

fn fuzzy_skin_config(generator: &str) -> DynamicConfig {
    settings(&[
        ("wall_generator", generator),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("wall_loops", "1"),
        ("fuzzy_skin", "external"),
        ("fuzzy_skin_noise_type", "classic"),
        ("fuzzy_skin_thickness", "0.3"),
        ("fuzzy_skin_point_distance", "0.8"),
    ])
}

fn mid_span_wall_spread(print: &Print, z: f64) -> f64 {
    let Some(layer) = print.objects[0].layers.iter().find(|layer| (layer.print_z - z).abs() < 1e-4) else {
        return -1.;
    };
    let bounds = layer.lslices.extents();
    let x_min = bounds.min.x + bounds.size().x / 5;
    let x_max = bounds.max.x - bounds.size().x / 5;
    let mut spread = 0;
    for south in [true, false] {
        let (mut lo, mut hi) = (bounds.max.y, bounds.min.y);
        for region in &layer.regions {
            let walls = region.perimeters.flatten(false);
            for point in walls.entities.iter().flat_map(|e| e.paths()).flat_map(|path| &path.polyline.points) {
                if point.x > x_min && point.x < x_max && (point.y < bounds.center().y) == south {
                    lo = lo.min(point.y);
                    hi = hi.max(point.y);
                }
            }
        }
        spread = spread.max(hi - lo);
    }
    Scale::Standard.unscaled(spread)
}

#[test]
fn fuzzy_skin_leaves_bridge_walls_smooth() {
    // TestMesh::bridge in test_helpers.cpp.
    let mesh = IndexedTriangleSet::new(
        vec![
            [75., 84.5, 8.],
            [125., 84.5, 8.],
            [75., 94.5, 8.],
            [120., 84.5, 5.],
            [125., 94.5, 8.],
            [75., 84.5, 0.],
            [80., 84.5, 5.],
            [125., 84.5, 0.],
            [125., 94.5, 0.],
            [80., 94.5, 5.],
            [75., 94.5, 0.],
            [120., 94.5, 5.],
            [120., 84.5, 0.],
            [80., 94.5, 0.],
            [80., 84.5, 0.],
            [120., 94.5, 0.],
        ],
        vec![
            [0, 1, 2],
            [1, 0, 3],
            [2, 1, 4],
            [2, 5, 0],
            [0, 6, 3],
            [1, 3, 7],
            [1, 8, 4],
            [4, 9, 2],
            [10, 5, 2],
            [5, 6, 0],
            [6, 11, 3],
            [3, 12, 7],
            [7, 8, 1],
            [4, 8, 11],
            [4, 11, 9],
            [9, 10, 2],
            [10, 13, 5],
            [14, 6, 5],
            [9, 11, 6],
            [11, 12, 3],
            [12, 8, 7],
            [11, 8, 15],
            [13, 10, 9],
            [5, 13, 14],
            [14, 13, 6],
            [6, 13, 9],
            [15, 12, 11],
            [15, 8, 12],
        ],
    )
    .unwrap();
    for generator in ["classic", "arachne"] {
        let config = fuzzy_skin_config(generator);
        let print = slice_model(arranged(mesh_model(mesh.clone(), [0.; 3]), &config), config);
        assert!(mid_span_wall_spread(&print, 5.6) > 0.1, "{generator}");
        let bridged = mid_span_wall_spread(&print, 5.2);
        assert!((0. ..0.001).contains(&bridged), "{generator}: {bridged}");
    }
}

#[test]
fn fuzzy_skin_leaves_walls_over_an_empty_layer_smooth() {
    let mut mesh = its_make_cube(20., 20., 3.);
    let mut floating = mesh.clone();
    floating.translate([0., 0., 5.]);
    mesh.merge(&floating);
    for generator in ["classic", "arachne"] {
        let config = fuzzy_skin_config(generator);
        let print = slice_model(arranged(mesh_model(mesh.clone(), [0.; 3]), &config), config);
        assert!(mid_span_wall_spread(&print, 5.6) > 0.1, "{generator}");
        let floating = mid_span_wall_spread(&print, 5.2);
        assert!((0. ..0.001).contains(&floating), "{generator}: {floating}");
    }
}

fn square_tube(wall: f64, far: f64, count: &str, direction: &str) -> Print {
    let config = settings(&[
        ("wall_generator", "classic"),
        ("wall_direction", direction),
        ("wall_loops", count),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("outer_wall_line_width", "0.42"),
        ("inner_wall_line_width", "0.45"),
        ("detect_thin_wall", "0"),
        ("filter_out_gap_fill", "0"),
        ("top_shell_layers", "3"),
        ("bottom_shell_layers", "3"),
        ("only_one_wall_top", "1"),
        ("only_one_wall_first_layer", "1"),
        ("overhang_reverse", "0"),
        ("sparse_infill_density", "15%"),
    ]);
    let mut cavity = its_make_cube(20. - 2. * wall, 20. - wall - far, 5.);
    cavity.translate([wall as f32, wall as f32, 0.]);
    let mut model = mesh_model(its_make_cube(20., 20., 5.), [0.; 3]);
    model.objects[0].add_volume(cavity, ModelVolumeType::NegativeVolume);
    slice_model(model, config)
}

fn check_square_tube_directions(wall: f64, far: f64, touching: bool) {
    for count in ["1", "2"] {
        for direction in ["ccw", "cw"] {
            let print = square_tube(wall, far, count, direction);
            let layers = &print.objects[0].layers;
            assert_eq!(layers.len(), 25);
            let middle = &layers[layers.len() / 2];
            let gap: usize = middle.regions.iter().map(|r| r.thin_fills.flatten(false).entities.len()).sum();
            if touching {
                assert_eq!(gap, 0);
                assert_eq!(wall_islands(middle).flatten().filter(|wall| wall.inset_idx > 0).count(), 0);
            } else if wall < 2. {
                assert!(gap > 0);
            }
            for (i, layer) in layers.iter().enumerate() {
                let mut contours = Vec::new();
                let mut holes = Vec::new();
                for wall in wall_islands(layer).flatten().filter(|wall| wall.inset_idx <= 0) {
                    let directions = if wall.loop_role == ExtrusionLoop::HOLE { &mut holes } else { &mut contours };
                    directions.push(wall.polygon().is_counter_clockwise());
                }
                let ccw = direction == "ccw";
                assert_eq!(contours, [ccw], "{wall}, {far}, {count}, {direction}, layer {i}");
                assert_eq!(holes, [ccw == touching], "{wall}, {far}, {count}, {direction}, layer {i}");
            }
        }
    }
}

#[test]
fn holes_run_against_the_wall_direction() {
    for (wall, far) in [(7., 7.), (1., 1.), (1., 3.)] {
        check_square_tube_directions(wall, far, false);
    }
}

#[test]
fn a_hole_that_touches_its_contour_runs_in_the_same_direction() {
    check_square_tube_directions(0.8, 0.8, true);
}

const TUBE_RADIUS: f64 = 11.5;
const INNER_OUTER: &str = "inner wall/outer wall";
const OUTER_INNER: &str = "outer wall/inner wall";
const INNER_OUTER_INNER: &str = "inner-outer-inner wall";
const WALL_SEQUENCES: [&str; 3] = [INNER_OUTER, OUTER_INNER, INNER_OUTER_INNER];

fn cylinder(radius: f64, height: f64) -> IndexedTriangleSet {
    orca_mesh::its_make_cylinder(radius, height, 2. * std::f64::consts::PI / 180.)
}

fn tube_config(generator: &str, count: &str) -> DynamicConfig {
    settings(&[
        ("wall_generator", generator),
        ("wall_loops", count),
        ("wall_sequence", INNER_OUTER),
        ("wall_direction", "ccw"),
        ("layer_height", "0.2"),
        ("initial_layer_print_height", "0.2"),
        ("nozzle_diameter", "0.4"),
        ("outer_wall_line_width", "0.5"),
        ("inner_wall_line_width", "0.5"),
        ("precise_outer_wall", "1"),
        ("detect_thin_wall", "0"),
        ("only_one_wall_top", "0"),
        ("only_one_wall_first_layer", "0"),
        ("brim_type", "no_brim"),
        ("detect_overhang_wall", "1"),
        ("overhang_reverse", "0"),
        ("overhang_reverse_threshold", "0%"),
    ])
}

fn round_tube(wall: f64) -> Model {
    let mut model = mesh_model(cylinder(TUBE_RADIUS, 2.), [0.; 3]);
    model.objects[0].add_volume(cylinder(TUBE_RADIUS - wall, 2.), ModelVolumeType::NegativeVolume);
    model
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Contour,
    Hole,
    Centre,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TubeLoop {
    side: Side,
    inset: i32,
    ccw: bool,
}

fn tube_loops(print: &Print, wall: f64) -> Vec<Vec<TubeLoop>> {
    let centre = TUBE_RADIUS - 0.5 * wall;
    print.objects[0]
        .layers
        .iter()
        .map(|layer| {
            let axis = layer.lslices.extents().center();
            wall_islands(layer)
                .flatten()
                .map(|wall| {
                    let polygon = wall.polygon();
                    let radius = polygon
                        .points
                        .iter()
                        .map(|p| (p.x as f64 - axis.x as f64).hypot(p.y as f64 - axis.y as f64))
                        .sum::<f64>()
                        * Scale::Standard.factor()
                        / polygon.points.len() as f64;
                    let side = if radius > centre + 0.1 {
                        Side::Contour
                    } else if radius < centre - 0.1 {
                        Side::Hole
                    } else {
                        Side::Centre
                    };
                    TubeLoop { side, inset: wall.inset_idx, ccw: polygon.is_counter_clockwise() }
                })
                .collect()
        })
        .collect()
}

fn side_insets(loops: &[TubeLoop], side: Side) -> Vec<i32> {
    loops.iter().filter(|wall| wall.side == side || wall.side == Side::Centre).map(|wall| wall.inset).collect()
}

fn sequence_insets(sequence: &str, first: bool, deepest: i32) -> Vec<i32> {
    if sequence == INNER_OUTER || sequence == INNER_OUTER_INNER && first {
        (0..=deepest).rev().collect()
    } else if sequence == OUTER_INNER || deepest < 2 {
        (0..=deepest).collect()
    } else {
        (2..=deepest).rev().chain([0, 1]).collect()
    }
}

fn wall_order(loops: &[TubeLoop]) -> Vec<(Side, i32)> {
    loops.iter().map(|wall| (wall.side, wall.inset)).collect()
}

#[test]
fn each_side_of_a_tube_follows_the_wall_sequence() {
    for (width, count, arachne, classic) in
        [(1.5, "3", 2, 1), (2., "2", 2, 2), (2.5, "3", 3, 2), (3., "3", 3, 3), (4., "4", 4, 4)]
    {
        for (generator, sides) in [("classic", classic), ("arachne", arachne)] {
            for sequence in WALL_SEQUENCES {
                let mut config = tube_config(generator, count);
                set_options(&mut config, &[("wall_sequence", sequence)]);
                let layers = tube_loops(&slice_model(round_tube(width), config), width);
                assert_eq!(layers.len(), 10);
                for (i, loops) in layers.iter().enumerate() {
                    for side in [Side::Contour, Side::Hole] {
                        let insets = side_insets(loops, side);
                        assert_eq!(insets.len(), sides as usize);
                        assert_eq!(
                            insets,
                            sequence_insets(sequence, i == 0, sides - 1),
                            "{width}, {generator}, {sequence}, layer {i}, {side:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn thin_holes_print_before_the_contour_unless_outer_walls_go_first() {
    for generator in ["classic", "arachne"] {
        for sequence in WALL_SEQUENCES {
            let mut config = tube_config(generator, "3");
            set_options(&mut config, &[("wall_sequence", sequence)]);
            let layers = tube_loops(&slice_model(round_tube(1.), config), 1.);
            assert_eq!(layers.len(), 10);
            let first = if sequence == OUTER_INNER { Side::Contour } else { Side::Hole };
            for (i, loops) in layers.iter().enumerate() {
                assert_eq!(loops.len(), 2);
                assert_ne!(loops[0].side, loops[1].side);
                assert_eq!(loops[0].side, first, "{generator}, {sequence}, layer {i}");
            }
        }
    }
}

#[test]
fn inner_outer_inner_prints_a_narrow_tubes_hole_first_and_middle_last() {
    for generator in ["classic", "arachne"] {
        let mut config = tube_config(generator, "3");
        set_options(&mut config, &[("wall_sequence", INNER_OUTER_INNER)]);
        let layers = tube_loops(&slice_model(round_tube(1.5), config), 1.5);
        assert_eq!(layers.len(), 10);
        let expected = if generator == "arachne" {
            &[(Side::Hole, 0), (Side::Contour, 0), (Side::Centre, 1)][..]
        } else {
            &[(Side::Hole, 0), (Side::Contour, 0)][..]
        };
        for (i, loops) in layers.iter().enumerate().skip(1) {
            assert_eq!(wall_order(loops), expected, "{generator}, layer {i}");
        }
    }
}

fn inset(entity: &ExtrusionEntity) -> i32 {
    match entity {
        ExtrusionEntity::Path(path) => path.inset_idx,
        ExtrusionEntity::Loop(wall) => wall.inset_idx,
        ExtrusionEntity::MultiPath { inset_idx, .. } => *inset_idx,
        ExtrusionEntity::Collection(collection) => collection.inset_idx,
    }
}

#[test]
fn inner_outer_inner_puts_both_outer_walls_before_shared_inner_walls() {
    let mut config = tube_config("arachne", "3");
    set_options(&mut config, &[("wall_sequence", INNER_OUTER_INNER)]);
    let mut model = Model::default();
    let object = model.add_object();
    for y in [7., -7.] {
        let mut lobe = cylinder(12., 2.);
        lobe.translate([0., y, 0.]);
        object.add_volume(lobe, ModelVolumeType::ModelPart);
    }
    object.add_volume(cylinder(8.75, 2.), ModelVolumeType::NegativeVolume);
    object.add_instance(Default::default());
    object.ensure_on_bed(false);
    let print = slice_model(model, config);
    let layers = &print.objects[0].layers;
    assert_eq!(layers.len(), 10);
    for (i, layer) in layers.iter().enumerate().skip(1) {
        let (mut hole, mut contour) = (None, None);
        let mut insets = Vec::new();
        for entity in layer.regions.iter().flat_map(|region| region.perimeters.flatten(false).entities) {
            if let ExtrusionEntity::Loop(wall) = &entity
                && wall.inset_idx == 0
            {
                let side = if wall.loop_role & ExtrusionLoop::HOLE != 0 { &mut hole } else { &mut contour };
                *side = Some(insets.len());
            }
            insets.push(inset(&entity));
        }
        let (hole, contour) = (hole.unwrap(), contour.unwrap());
        assert!(insets.contains(&1));
        assert!(insets.contains(&2));
        let first_outer = hole.min(contour);
        let last_outer = hole.max(contour);
        assert_eq!(last_outer, first_outer + 1, "layer {i}");
        for (j, depth) in insets.into_iter().enumerate() {
            if depth >= 2 {
                assert!(j < first_outer, "layer {i}, {j}, {depth}");
            } else if depth == 1 {
                assert!(j > last_outer, "layer {i}, {j}, {depth}");
            }
        }
    }
}

#[test]
fn walls_beside_a_top_surface_keep_wall_order_by_depth() {
    for shape in [Side::Hole, Side::Contour] {
        for sequence in WALL_SEQUENCES {
            let mut config = tube_config("arachne", "3");
            set_options(
                &mut config,
                &[
                    ("wall_sequence", sequence),
                    ("only_one_wall_top", "1"),
                    ("top_shell_layers", "3"),
                    ("top_surface_density", "100%"),
                    ("top_surface_expansion", "0"),
                ],
            );
            let (model, z) = if shape == Side::Hole {
                let mut slab = its_make_cube(24., 24., 2.);
                slab.translate([-12., -12., 0.]);
                let mut model = mesh_model(slab, [0.; 3]);
                model.objects[0].add_volume(cylinder(5., 4.), ModelVolumeType::ModelPart);
                model.objects[0].add_volume(cylinder(3., 4.), ModelVolumeType::NegativeVolume);
                (model, 2.)
            } else {
                let mut cup = mesh_model(cylinder(6., 3.), [0.; 3]);
                let mut inside = cylinder(4., 3.);
                inside.translate([0., 0., 1.2]);
                cup.objects[0].add_volume(inside, ModelVolumeType::NegativeVolume);
                (cup, 1.2)
            };
            let print = slice_model(model, config);
            let layer = layer_at(&print, z);
            let mut radii = Vec::new();
            let mut outer = None;
            for entity in layer.regions.iter().flat_map(|region| region.perimeters.flatten(false).entities) {
                let line = entity.as_polyline().unwrap();
                let radius = line.points.iter().map(|p| (p.x as f64).hypot(p.y as f64)).sum::<f64>()
                    * Scale::Standard.factor()
                    / line.points.len() as f64;
                if radius <= 8. {
                    if inset(&entity) == 0 {
                        outer = Some(radii.len());
                    }
                    radii.push(radius);
                }
            }
            let outer = outer.unwrap();
            let (mut first, mut deeper) = (Vec::new(), Vec::new());
            for (i, radius) in radii.iter().enumerate().filter(|(i, _)| *i != outer) {
                if (radius - radii[outer]).abs() > 0.75 {
                    deeper.push(i);
                } else {
                    first.push(i);
                }
            }
            assert!(!first.is_empty());
            assert!(!deeper.is_empty());
            match sequence {
                INNER_OUTER => {
                    assert!(deeper.last() < first.first(), "{shape:?}, {sequence}, {radii:?}");
                    assert!(first.last().copied().unwrap() < outer, "{shape:?}, {sequence}, {radii:?}");
                }
                OUTER_INNER => {
                    assert!(outer < first[0], "{shape:?}, {sequence}, {radii:?}");
                    assert!(first.last() < deeper.first(), "{shape:?}, {sequence}, {radii:?}");
                }
                _ => {
                    assert!(deeper.last().copied().unwrap() < outer, "{shape:?}, {sequence}, {radii:?}");
                    assert!(outer < first[0], "{shape:?}, {sequence}, {radii:?}");
                }
            }
        }
    }
}

#[test]
fn tube_contours_and_holes_use_their_expected_wall_directions() {
    for width in [1., 1.5, 2., 3.] {
        for generator in ["classic", "arachne"] {
            for direction in ["ccw", "cw"] {
                let mut config = tube_config(generator, "3");
                set_options(&mut config, &[("wall_direction", direction)]);
                let layers = tube_loops(&slice_model(round_tube(width), config), width);
                assert_eq!(layers.len(), 10);
                for (i, loops) in layers.iter().enumerate() {
                    assert!(loops.iter().any(|wall| wall.side == Side::Contour));
                    assert!(loops.iter().any(|wall| wall.side == Side::Hole));
                    for wall in loops {
                        let with_contour = wall.side != Side::Hole || width == 1.;
                        assert_eq!(
                            wall.ccw,
                            with_contour == (direction == "ccw"),
                            "{generator}, {width}, {direction}, layer {i}, {wall:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn reverse_on_even_changes_wall_directions_without_reordering_them() {
    for width in [1., 1.5, 3.] {
        for generator in ["classic", "arachne"] {
            for internal in ["0", "1"] {
                let get_loops = |reverse| {
                    let mut config = tube_config(generator, "3");
                    set_options(
                        &mut config,
                        &[("overhang_reverse", reverse), ("overhang_reverse_internal_only", internal)],
                    );
                    tube_loops(&slice_model(round_tube(width), config), width)
                };
                let plain = get_loops("0");
                let reversed = get_loops("1");
                assert_eq!(plain.len(), 10);
                assert_eq!(reversed.len(), plain.len());
                for (i, (plain, reversed)) in plain.iter().zip(&reversed).enumerate() {
                    assert_eq!(reversed.len(), plain.len());
                    for (normal, reverse) in plain.iter().zip(reversed) {
                        assert_eq!(reverse.side, normal.side);
                        assert_eq!(reverse.inset, normal.inset);
                        let flips = i % 2 == 1 && (internal == "0" || normal.inset > 0);
                        assert_eq!(
                            reverse.ccw,
                            normal.ccw != flips,
                            "{generator}, {width}, internal {internal}, layer {i}"
                        );
                    }
                }
            }
        }
    }
}

fn brim_config(generator: &str, sequence: &str, brim: &str, width: &str) -> DynamicConfig {
    let mut config = tube_config(generator, "3");
    set_options(&mut config, &[("wall_sequence", sequence), ("brim_type", brim), ("brim_width", width)]);
    config
}

#[test]
fn a_brim_against_outer_walls_makes_the_first_layer_print_them_first() {
    for (brim, brim_width, outer_first) in [
        ("no_brim", "5", false),
        ("inner_only", "5", false),
        ("auto_brim", "5", false),
        ("outer_only", "0", false),
        ("outer_only", "5", true),
        ("outer_and_inner", "5", true),
        ("leading_edge_only", "5", true),
    ] {
        for width in [1., 3.] {
            for generator in ["classic", "arachne"] {
                for sequence in [INNER_OUTER, INNER_OUTER_INNER] {
                    let print = slice_model(round_tube(width), brim_config(generator, sequence, brim, brim_width));
                    let layers = tube_loops(&print, width);
                    assert_eq!(layers.len(), 10);
                    let walls = if width == 1. { 1 } else { 3 };
                    for (i, loops) in layers.iter().take(2).enumerate() {
                        let outer = outer_first && i == 0;
                        for side in [Side::Contour, Side::Hole] {
                            let insets = side_insets(loops, side);
                            assert_eq!(insets.len(), walls);
                            let sequence = if outer { OUTER_INNER } else { sequence };
                            assert_eq!(
                                insets,
                                sequence_insets(sequence, i == 0, walls as i32 - 1),
                                "{generator}, {brim} {brim_width}, {width}, {sequence}, layer {i}, {side:?}"
                            );
                        }
                        if width == 1. {
                            assert_eq!(loops[0].side, if outer { Side::Contour } else { Side::Hole });
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn changing_the_brim_updates_the_first_layers_wall_order() {
    for (from, from_width, to, to_width) in [
        ("outer_only", "0", "outer_only", "5"),
        ("outer_only", "5", "outer_only", "0"),
        ("no_brim", "5", "outer_and_inner", "5"),
        ("outer_and_inner", "5", "inner_only", "5"),
    ] {
        for generator in ["classic", "arachne"] {
            let m = round_tube(3.);
            let mut print = slice_model(m.clone(), brim_config(generator, INNER_OUTER, from, from_width));
            let before = wall_order(&tube_loops(&print, 3.)[0]);
            let after_config = brim_config(generator, INNER_OUTER, to, to_width);
            print.apply(m.clone(), after_config.clone()).unwrap();
            plate::process_valid(&mut print, 0).unwrap();
            let after = wall_order(&tube_loops(&print, 3.)[0]);
            let fresh = wall_order(&tube_loops(&slice_model(m, after_config), 3.)[0]);
            assert_ne!(before, fresh, "{generator}, {from} {from_width} -> {to} {to_width}");
            assert_eq!(after, fresh, "{generator}, {from} {from_width} -> {to} {to_width}");
        }
    }
}
