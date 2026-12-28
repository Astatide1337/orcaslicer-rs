#[path = "../examples/replay.rs"]
mod replay;
use orca_voronoi::slicer::*;
#[test]
fn boost_fixtures() {
    let mut count = 0;
    for line in include_str!("fixtures.tsv").lines() {
        let (input, expected) = line.split_once('\t').unwrap();
        assert_eq!(replay::replay(input, false), expected, "{input}");
        count += 1;
    }
    assert_eq!(count, 100);
}
const SQUARE: [Segment; 4] = [
    [0, 0, 100, 0],
    [100, 0, 100, 100],
    [100, 100, 0, 100],
    [0, 100, 0, 0],
];
#[test]
fn oriented_cells_and_colors() {
    let result = construct_checked(&SQUARE).unwrap();
    assert_eq!(result.initial_issue, None);
    assert_eq!(result.rotation, None);
    let mut d = result.diagram;
    assert!(planar_intersection(&d));
    for id in d.decoupled_cells_iter() {
        let c = *d.cell(id).unwrap();
        if c.contains_segment() {
            assert!(segment_cell_range(&d, &c, &SQUARE).is_some())
        }
        d.cell_mut(id).set_color(1 << 47);
        assert_eq!(d.cell(id).unwrap().source_category(), c.source_category());
        assert_eq!(d.cell(id).unwrap().get_color(), 1 << 47);
    }
    for i in d.decoupled_edges_iter() {
        let primary = d.edge(i).unwrap().is_primary();
        d.edge_mut(i).set_color(13);
        assert_eq!(d.edge(i).unwrap().get_color(), 13);
        assert_eq!(d.edge(i).unwrap().is_primary(), primary);
    }
    for i in d.decoupled_vertices_iter() {
        d.vertex_mut(i).set_color(99);
        assert_eq!(d.vertex(i).unwrap().get_color(), 99);
    }
}
#[test]
fn missing_endpoint_retries_all_angles() {
    let result = construct_checked(&SQUARE[..1]).unwrap();
    assert_eq!(result.issue, Some(Issue::MissingVertex));
    assert_eq!(result.rotation, Some(std::f64::consts::PI / 11.));
}
#[test]
fn parabola_endpoints_and_apex() {
    let p = discretize_parabola([0, 10], [-100, 0, 100, 0], [-10, 10], [10, 10], 100, 0.5);
    assert_eq!(p, vec![[-10, 10], [0, 5], [2, 5], [10, 10]]);
}

#[test]
fn missing_vertex_one_from_orca() {
    let a = 25_000_000;
    let p = [[a, a], [-a, a], [-a, -a], [-12_412_500, -a], [a, -a]];
    let lines: Vec<_> = p
        .iter()
        .zip(p.iter().cycle().skip(1))
        .map(|(&[x, y], &[u, v])| [x, y, u, v])
        .collect();
    let result = construct_checked(&lines).unwrap();
    assert_eq!(result.initial_issue, Some(Issue::MissingVertex));
    assert_eq!(result.rotation, Some(std::f64::consts::PI / 6.));
    assert_eq!(result.issue, None);
    for [x, y] in p {
        assert!(
            result
                .diagram
                .vertices()
                .iter()
                .any(|v| v.x() == x as f64 && v.y() == y as f64)
        );
    }
    assert!(result.diagram.vertices().iter().all(|v| v.get_color() == 0));
}
