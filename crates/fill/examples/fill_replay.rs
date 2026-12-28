use orca_fill::*;
use orca_geometry::*;
use orca_toolpath::{ExtrusionRole, Flow};
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    let mut input = line.split_whitespace();
    macro_rules! read {
        () => {
            input.next().unwrap().parse().unwrap()
        };
    }
    let pattern: u8 = read!();
    let angle = read!();
    let layer = read!();
    let z = read!();
    let mut f = Fill { spacing: read!(), overlap: read!(), loop_clipping: read!(), scale: Scale::Standard };
    let params = FillParams {
        density: read!(),
        multiline: read!(),
        order: match input.next() {
            Some("1") => SurfaceFillOrder::Outward,
            Some("2") => SurfaceFillOrder::Inward,
            _ => SurfaceFillOrder::Default,
        },
        dont_adjust: input.next() == Some("0"),
        smooth_factor: read!(),
        resolution: read!(),
        anchor_length: read!(),
        anchor_length_max: read!(),
        dont_sort: false,
    };
    let n: usize = read!();
    let mut rings = (0..n).map(|_| {
        let k: usize = read!();
        Polygon::new((0..k).map(|_| Point::new(read!(), read!())).collect())
    });
    let surface = ExPolygon { contour: rings.next().unwrap(), holes: rings.collect() };
    let spacing = f.spacing;
    if pattern >= 34 {
        let mut out = String::new();
        let entities = if pattern == 38 {
            let flow = Flow::new((spacing + 0.05) as f32, 0.2, 0.4).unwrap();
            let lines = f.concentric(&surface, FillParams { density: 1., dont_adjust: false, multiline: 1, ..params });
            let Some(mut c) = f
                .extrusion(
                    lines,
                    FillExtrusion {
                        flow,
                        role: ExtrusionRole::SolidInfill,
                        can_reverse: true,
                        no_sort: true,
                        keep_fill_order: params.order != SurfaceFillOrder::Default,
                        flow_calibration: false,
                        using_internal_flow: false,
                    },
                )
                .unwrap()
            else {
                return "0".into();
            };
            f.fill_gaps(
                &mut c,
                GapFill {
                    target: orca_config::enums::GapFillTarget::Everywhere,
                    internal_solid: false,
                    no_overlap: &[surface],
                    filter_length: 0.15,
                    density: 1.,
                    role: ExtrusionRole::SolidInfill,
                    flow,
                },
                |region, _, _| {
                    let n: usize = read!();
                    assert_eq!(region.holes.len() + 1, n);
                    for ring in region.contours() {
                        let k: usize = read!();
                        let points: Vec<_> = (0..k).map(|_| Point::new(read!(), read!())).collect();
                        assert_eq!(ring.points, points)
                    }
                    let count: usize = read!();
                    (0..count)
                        .map(|_| {
                            let n: usize = read!();
                            let path = Polyline::new((0..n).map(|_| Point::new(read!(), read!())).collect());
                            let width = (0..2 * (n - 1))
                                .map(|_| f64::from_bits(u64::from_str_radix(input.next().unwrap(), 16).unwrap()))
                                .collect();
                            ThickPolyline { path, width, endpoints: [false; 2] }
                        })
                        .collect()
                },
            )
            .unwrap();
            assert!(input.next().is_none());
            write!(out, "1 {} ", c.no_sort as u8).unwrap();
            c.entities
        } else if pattern >= 35 {
            let flow = Flow::new((spacing + 0.05) as f32, 0.2, 0.4).unwrap();
            let mode = [WallPattern::Concentric, WallPattern::ConcentricInternal, WallPattern::SpiralInset]
                [pattern as usize - 35];
            let lines = f.concentric_arachne(
                &[surface],
                mode,
                FillParams { density: 1., dont_adjust: false, ..params },
                flow,
                [0.4, 0.2],
                |_| {
                    let n: usize = read!();
                    (0..n)
                        .map(|_| {
                            let inset = read!();
                            let closed = input.next() == Some("1");
                            let n: usize = read!();
                            let path = Polyline::new((0..n).map(|_| Point::new(read!(), read!())).collect());
                            let width = (0..2 * (n - 1))
                                .map(|_| f64::from_bits(u64::from_str_radix(input.next().unwrap(), 16).unwrap()))
                                .collect();
                            Wall { inset, closed, line: ThickPolyline { path, width, endpoints: [false; 2] } }
                        })
                        .collect()
                },
            );
            assert!(input.next().is_none());
            let Some(c) = f
                .wall_extrusion(
                    &lines,
                    FillExtrusion {
                        flow,
                        role: ExtrusionRole::SolidInfill,
                        can_reverse: true,
                        using_internal_flow: false,
                        no_sort: true,
                        keep_fill_order: params.order != SurfaceFillOrder::Default,
                        flow_calibration: false,
                    },
                    pattern == 36,
                )
                .unwrap()
            else {
                return "0".into();
            };
            write!(out, "1 {} ", c.no_sort as u8).unwrap();
            c.entities
        } else {
            let mut path = surface.contour.points;
            if layer % 2 == 1 {
                path.push(path[0])
            }
            let width = (0..path.len() - 1)
                .flat_map(|i| [i, i + 1])
                .map(|j| 180000. + (((j + layer) * 71237) % 310000) as f64)
                .collect();
            variable_width(
                &[ThickPolyline { path: Polyline::new(path), width, endpoints: [false; 2] }],
                ExtrusionRole::GapFill,
                Flow::new((spacing + 0.05) as f32, 0.2, 0.4).unwrap(),
                f.scale,
            )
            .unwrap()
        };
        write!(out, "{}", entities.len()).unwrap();
        for e in entities {
            write!(out, " {}", e.paths().len()).unwrap();
            for p in e.paths() {
                write!(
                    out,
                    " {:x} {:x} {:x} {}",
                    p.width.to_bits(),
                    p.height.to_bits(),
                    p.mm3_per_mm.to_bits(),
                    p.polyline.points.len()
                )
                .unwrap();
                for q in &p.polyline.points {
                    write!(out, " {} {}", q.x, q.y).unwrap()
                }
            }
        }
        return out;
    }
    let mut locked = vec![];
    let paths = if pattern == 0 {
        f.concentric(&surface, params)
    } else if pattern == 31 || pattern == 32 {
        let b = surface.extents();
        let vertices: Vec<_> = (0..8)
            .map(|i| {
                adaptive::to_octree([
                    f.scale.unscaled(if i & 1 == 0 { b.min.x } else { b.max.x }),
                    f.scale.unscaled(if i & 2 == 0 { b.min.y } else { b.max.y }),
                    z + if i & 4 == 0 { -3. } else { 2.5 },
                ])
                .map(|v| v as f32)
            })
            .collect();
        let tree = adaptive::Octree::build(
            &vertices,
            &[
                [0, 2, 3],
                [0, 3, 1],
                [4, 5, 7],
                [4, 7, 6],
                [0, 1, 5],
                [0, 5, 4],
                [2, 6, 7],
                [2, 7, 3],
                [0, 4, 6],
                [0, 6, 2],
                [1, 3, 7],
                [1, 7, 5],
            ],
            &[],
            spacing / (params.density * (1. / 3.)) as f64 * params.multiline as f64,
            pattern == 32,
        );
        f.adaptive_cubic(&surface, params, &tree, z, layer, 1)
    } else if pattern == 30 {
        let outlines: Vec<_> = surface.paths().map(|p| Polygon::new(p.to_vec())).collect();
        let wall = f.scale.scaled(0.1 + 0.01 * (layer % 14) as f64);
        let settings = lightning::Settings {
            wall,
            radius: ((f.scale.scaled(spacing) * params.multiline as Coord) as f64 / (params.density as f64).min(0.22))
                as Coord,
            prune: wall,
            straighten: wall,
            scale: f.scale,
        };
        let mut slices = vec![outlines; 1 + layer % 3];
        if layer % 3 != 0 && layer % 2 != 0 {
            *slices.last_mut().unwrap() = offset(&slices[0], -((3 * wall) as f32), Join::MITER);
        }
        let trees = lightning::generate(&slices, settings);
        f.lightning(&surface, params, &trees[0])
    } else if (27..=29).contains(&pattern) {
        use orca_config::enums::{AdaptiveInfillGradient, AdaptiveInfillMode, ConfigEnum};
        let origin = surface.extents().center();
        let mut body = surface.clone();
        body.translate(-origin);
        let field = AdaptiveInfillField::new(
            &[FieldSlice { bottom: z - 2., top: z + 1.5, regions: std::slice::from_ref(&body) }],
            body.extents(),
            AdaptiveInfillMode::from_i32(1 + (layer % 7) as i32).unwrap(),
            f.scale,
        );
        f.adaptive_tpms(
            &surface,
            params,
            AdaptiveTpms {
                field: &field,
                origin,
                z,
                height: 0.1 + 0.01 * (layer % 14) as f64,
                angle,
                equation: [Equation::SchwarzD, Equation::Gyroid, Equation::FischerKoch][pattern as usize - 27],
                interior: 0.11 + 0.04 * (layer % 13) as f32,
                gradient: AdaptiveInfillGradient::from_i32((layer % 3) as i32).unwrap(),
            },
        )
    } else if pattern == 26 {
        f.support_base(&surface, params, angle, surface.extents().center())
    } else if pattern == 24 {
        f.tpms_fk(&surface, params, angle, z, surface.extents().center())
    } else if pattern == 25 {
        f.gyroid_optimized(&surface, params, angle, z, surface.extents().center(), 0.1 + 0.01 * (layer % 14) as f64)
    } else if pattern >= 11 {
        use orca_config::enums::InfillPattern::*;
        let sweep = SweepLayer {
            pattern: if pattern == 33 {
                LockedZag
            } else {
                [
                    Grid,
                    Triangles,
                    Stars,
                    Cubic,
                    QuarterCubic,
                    LateralHoneycomb,
                    LateralLattice,
                    Rectilinear,
                    AlignedRectilinear,
                    Monotonic,
                    MonotonicLine,
                    ZigZag,
                    CrossZag,
                ][pattern as usize - 11]
            },
            angle,
            layer,
            z,
            bounds: surface.extents(),
            lattice_angles: [(layer % 65) as f64, -((layer % 53) as f64)],
            overhang_angle: 15. + (layer % 60) as f32,
            link_max_length: if layer % 3 == 0 { 1500000 } else { 0 },
            horizontal_move: if pattern == 23 || pattern == 33 { (layer % 7) as f32 * 131031.2 } else { 0. },
            symmetry_axis: (layer % 7 == 0).then(|| surface.extents().center().x),
        };
        if pattern == 33 {
            let flow = Flow::new((spacing + 0.05) as f32, (0.1 + 0.01 * (layer % 14) as f64) as f32, 0.4).unwrap();
            locked = f.locked_zag(
                &surface,
                params,
                sweep,
                [(spacing * 2e6) as f32, (spacing * 450000.) as f32],
                [
                    LockedRegions {
                        densities: &[(params.density, vec![surface.clone()])],
                        flows: &[(flow, vec![surface.clone()])],
                    },
                    LockedRegions {
                        densities: &[(0.7, vec![surface.clone()])],
                        flows: &[(Flow::new((spacing + 0.1) as f32, 0.2, 0.4).unwrap(), vec![surface.clone()])],
                    },
                ],
            );
            vec![]
        } else {
            f.rectilinear(&surface, params, sweep)
        }
    } else if pattern == 10 {
        f.spiral_inset(&surface, params)
    } else if (7..=9).contains(&pattern) {
        f.plane_path(
            &surface,
            params,
            [PlanePath::HilbertCurve, PlanePath::OctagramSpiral, PlanePath::ArchimedeanChords][pattern as usize - 7],
            angle,
            (layer % 2 == 1 && layer % 3 != 0).then(|| surface.extents()),
        )
    } else if pattern == 5 {
        f.honeycomb_3d(
            &surface,
            params,
            angle,
            HoneycombLayer {
                z,
                height: 0.1 + 0.01 * (layer % 14) as f64,
                thickness_layers: 1 + layer % 4,
                complete_top: layer % 3 == 0,
            },
            Point::new(0, 0),
        )
    } else if pattern == 6 {
        f.gyroid(&surface, params, angle, z, Point::new(0, 0))
    } else if pattern == 4 {
        f.cross_hatch(&surface, params, angle, z, Point::new(0, 0))
    } else if pattern == 3 {
        f.tpms_d(&surface, params, angle, z, Point::new(0, 0))
    } else if pattern == 2 {
        f.line(&surface, params, angle, layer, surface.extents().center())
    } else {
        f.honeycomb(&surface, params, angle, layer, Point::new(0, 0))
    };
    if layer % 2 == 1 || pattern == 33 {
        let flow = Flow::new((spacing + 0.05) as f32, (0.1 + 0.01 * (layer % 14) as f64) as f32, 0.4).unwrap();
        let extrusion = FillExtrusion {
            flow,
            role: if layer % 3 != 0 { ExtrusionRole::InternalInfill } else { ExtrusionRole::SolidInfill },
            can_reverse: layer % 5 != 0,
            using_internal_flow: layer % 7 == 0,
            no_sort: matches!(pattern, 0 | 10 | 20 | 21),
            keep_fill_order: params.order != SurfaceFillOrder::Default,
            flow_calibration: false,
        };
        let c =
            if pattern == 33 { f.locked_extrusion(locked, extrusion) } else { f.extrusion(paths, extrusion) }.unwrap();
        let mut out = format!("{:x} {}", f.spacing.to_bits(), c.is_some() as u8);
        if let Some(c) = c {
            write!(out, " {} {}", c.no_sort as u8, c.entities.len()).unwrap();
            for e in c.entities {
                let p = &e.paths()[0];
                write!(
                    out,
                    " {} {} {:x} {:x} {:x} {}",
                    p.role as u8,
                    p.can_reverse as u8,
                    p.width.to_bits(),
                    p.height.to_bits(),
                    p.mm3_per_mm.to_bits(),
                    p.polyline.points.len()
                )
                .unwrap();
                for q in &p.polyline.points {
                    write!(out, " {} {}", q.x, q.y).unwrap()
                }
            }
        }
        return out;
    }
    let mut out = format!("{:x} {}", f.spacing.to_bits(), paths.len());
    for p in paths {
        write!(out, " {}", p.points.len()).unwrap();
        for q in p.points {
            write!(out, " {} {}", q.x, q.y).unwrap()
        }
    }
    out
}
fn main() {
    use std::io::Write as _;
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lines() {
        writeln!(output, "{}", replay(&line.unwrap())).unwrap()
    }
}
#[test]
fn fixtures() {
    let mut answers = include_str!("../tests/answers.txt").lines();
    for line in include_str!("../tests/requests.txt").lines() {
        assert_eq!(replay(line), answers.next().unwrap())
    }
    assert_eq!(answers.next(), None);
}
