use orca_config::{DynamicConfig, Value, enums::ImexToolLayout, imex::*};
use orca_geometry::BoundingBoxf3;

const BED: ZoneBox = ZoneBox::new([0., 0.], [200., 200.]);
const MODE: &str = "parallel";

#[derive(Clone, Copy)]
struct Printer<'a> {
    gantry_count: i32,
    tools_per_gantry: i32,
    tool_layout: ImexToolLayout,
    active_tools: &'a str,
    clearance_x: f64,
    clearance_y: f64,
    margin: f64,
    is_imex: bool,
}
impl Default for Printer<'_> {
    fn default() -> Self {
        Self {
            gantry_count: 1,
            tools_per_gantry: 2,
            tool_layout: ImexToolLayout::FrontLeft,
            active_tools: "",
            clearance_x: 0.,
            clearance_y: 0.,
            margin: 0.,
            is_imex: true,
        }
    }
}
fn cfg(p: Printer<'_>) -> DynamicConfig {
    let mut c = DynamicConfig::default();
    for (key, value) in [
        ("is_imex", Value::Bool(p.is_imex)),
        ("imex_gantry_count", Value::Int(p.gantry_count)),
        ("imex_tools_per_gantry", Value::Int(p.tools_per_gantry)),
        ("imex_mode_names", Value::Strings(vec![PRIMARY.into(), MODE.into()])),
        ("imex_mode_active_tools", Value::Strings(vec![String::new(), p.active_tools.into()])),
        ("imex_nozzle_clearance_x", Value::Float(p.clearance_x)),
        ("imex_nozzle_clearance_y", Value::Float(p.clearance_y)),
        ("imex_carriage_margin", Value::Float(p.margin)),
    ] {
        c.insert(key, value);
    }
    let corner = match p.tool_layout {
        ImexToolLayout::FrontLeft => "front-left",
        ImexToolLayout::FrontRight => "front-right",
        ImexToolLayout::RearLeft => "rear-left",
        ImexToolLayout::RearRight => "rear-right",
    };
    c.set_deserialize(
        "imex_tool_layout",
        corner,
        &mut orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Disable),
    )
    .unwrap();
    c
}
fn layout(p: Printer<'_>, plate: &str, process: &str) -> ImexZoneLayout {
    compute_imex_zone_layout(&cfg(p), plate, process, BED)
}
fn check_point(p: [f64; 2], x: f64, y: f64) {
    near(p[0], x);
    near(p[1], y);
}
fn near(value: f64, expected: f64) {
    assert!((value - expected).abs() <= 1e-9, "{value} vs {expected}");
}
fn check_rect(b: ZoneBox, x0: f64, y0: f64, x1: f64, y1: f64) {
    check_point(b.min, x0, y0);
    check_point(b.max, x1, y1);
}
fn check_box_xy(b: BoundingBoxf3, x0: f64, y0: f64, x1: f64, y1: f64) {
    check_point([b.min[0], b.min[1]], x0, y0);
    check_point([b.max[0], b.max[1]], x1, y1);
}
fn is_empty(l: &ImexZoneLayout) -> bool {
    l == &ImexZoneLayout::default()
}

// tests/libslic3r/test_imex_zones.cpp:113
#[test]
fn registered_clearance() {
    let mut cfg = DynamicConfig::default();
    cfg.insert("is_imex", Value::Bool(true));
    cfg.insert("imex_gantry_count", Value::Int(1));
    cfg.insert("imex_tools_per_gantry", Value::Int(2));
    cfg.insert("imex_mode_names", Value::Strings(vec![MODE.into()]));
    cfg.insert("imex_mode_active_tools", Value::Strings(vec!["0:P,1:M".into()]));

    let l = compute_imex_zone_layout(&cfg, MODE, "", BED);

    assert_eq!(l.primary_head, 0);
    assert!(l.primary_zone_box.is_some());
    check_rect(l.primary_zone_box.unwrap(), 0.0, 0.0, 100.0, 200.0);

    assert_eq!(l.collision_zones.len(), 1);
    check_box_xy(l.collision_zones[0], 70.0, 0.0, 100.0, 200.0);

    assert!(l.margin_bands.is_empty());
}

// tests/libslic3r/test_imex_zones.cpp:140
#[test]
fn idex_mirror() {
    let p = Printer {
        gantry_count: 1,
        tools_per_gantry: 2,
        active_tools: "0:P,1:M",
        clearance_x: 5.0,
        margin: 2.0,
        ..Printer::default()
    };
    let l = layout(p, MODE, "");

    assert_eq!(l.primary_head, 0);
    assert!(l.primary_zone_box.is_some());
    check_rect(l.primary_zone_box.unwrap(), 0.0, 0.0, 100.0, 200.0);

    assert!(l.copy_zones.is_empty());
    assert_eq!(l.mirror_zones.len(), 1);
    check_rect(l.mirror_zones[0], 100.0, 0.0, 200.0, 200.0);

    assert_eq!(l.head_zone_centers.len(), 2);
    check_point(l.head_zone_centers[&0], 50.0, 100.0);
    check_point(l.head_zone_centers[&1], 150.0, 100.0);

    assert_eq!(l.secondary_zone_boxes.len(), 1);
    check_box_xy(l.secondary_zone_boxes[0], 100.0, 0.0, 200.0, 200.0);
    near(l.secondary_zone_boxes[0].min[2], -1.0);
    assert!(l.secondary_zone_boxes[0].max[2] > 1000.0);

    assert_eq!(l.collision_zones.len(), 1);
    check_box_xy(l.collision_zones[0], 95.0, 0.0, 100.0, 200.0);

    assert_eq!(l.margin_bands.len(), 1);
    check_rect(l.margin_bands[0], 93.0, 0.0, 95.0, 200.0);
}

// tests/libslic3r/test_imex_zones.cpp:181
#[test]
fn copy_without_collision() {
    let p = Printer {
        gantry_count: 1,
        tools_per_gantry: 2,
        active_tools: "0:P,1:C",
        clearance_x: 5.0,
        margin: 2.0,
        ..Printer::default()
    };
    let l = layout(p, MODE, "");

    assert_eq!(l.copy_zones.len(), 1);
    check_rect(l.copy_zones[0], 100.0, 0.0, 200.0, 200.0);
    assert!(l.mirror_zones.is_empty());
    assert_eq!(l.secondary_zone_boxes.len(), 1);
    assert!(l.collision_zones.is_empty());
    assert!(l.margin_bands.is_empty());
}

// tests/libslic3r/test_imex_zones.cpp:202
#[test]
fn tool_layout_corners() {
    for (corner, [x0, y0, x1, y1]) in [
        (ImexToolLayout::FrontLeft, [0., 0., 100., 100.]),
        (ImexToolLayout::FrontRight, [100., 0., 200., 100.]),
        (ImexToolLayout::RearLeft, [0., 100., 100., 200.]),
        (ImexToolLayout::RearRight, [100., 100., 200., 200.]),
    ] {
        let p = Printer {
            gantry_count: 2,
            tools_per_gantry: 2,
            tool_layout: corner,
            active_tools: "0:P,1:C,2:M,3:M",
            ..Printer::default()
        };
        let l = layout(p, MODE, "");

        assert!(l.primary_zone_box.is_some());
        check_rect(l.primary_zone_box.unwrap(), x0, y0, x1, y1);

        assert!(l.head_zone_centers.contains_key(&0));
        check_point(l.head_zone_centers[&0], 0.5 * (x0 + x1), 0.5 * (y0 + y1));

        assert_eq!(l.secondary_zone_boxes.len(), 3);
    }
}

// tests/libslic3r/test_imex_zones.cpp:236
#[test]
fn iqex_quadrants() {
    let p = Printer {
        gantry_count: 2,
        tools_per_gantry: 2,
        active_tools: "0:P,1:C,2:M,3:M",
        clearance_x: 6.0,
        clearance_y: 4.0,
        ..Printer::default()
    };
    let l = layout(p, MODE, "");

    assert!(l.primary_zone_box.is_some());
    check_rect(l.primary_zone_box.unwrap(), 0.0, 0.0, 100.0, 100.0);

    assert_eq!(l.copy_zones.len(), 1);
    check_rect(l.copy_zones[0], 100.0, 0.0, 200.0, 100.0);

    assert_eq!(l.mirror_zones.len(), 2);
    check_rect(l.mirror_zones[0], 0.0, 100.0, 100.0, 200.0);
    check_rect(l.mirror_zones[1], 100.0, 100.0, 200.0, 200.0);

    assert_eq!(l.secondary_zone_boxes.len(), 3);
    check_box_xy(l.secondary_zone_boxes[0], 100.0, 0.0, 200.0, 100.0);
    check_box_xy(l.secondary_zone_boxes[1], 0.0, 100.0, 100.0, 200.0);
    check_box_xy(l.secondary_zone_boxes[2], 100.0, 100.0, 200.0, 200.0);

    assert_eq!(l.collision_zones.len(), 1);
    check_box_xy(l.collision_zones[0], 0.0, 96.0, 100.0, 100.0);
    assert!(l.margin_bands.is_empty());
}

// tests/libslic3r/test_imex_zones.cpp:274
#[test]
fn span_collapses_gantry() {
    let p = Printer {
        gantry_count: 2,
        tools_per_gantry: 2,
        active_tools: "0:P,1:S,2:M,3:M",
        clearance_x: 6.0,
        clearance_y: 4.0,
        ..Printer::default()
    };
    let l = layout(p, MODE, "");

    assert_eq!(l.primary_head, 0);
    assert!(l.primary_zone_box.is_some());
    check_rect(l.primary_zone_box.unwrap(), 0.0, 0.0, 200.0, 100.0);

    assert_eq!(l.mirror_zones.len(), 1);
    check_rect(l.mirror_zones[0], 0.0, 100.0, 200.0, 200.0);
    assert!(l.copy_zones.is_empty());
    assert_eq!(l.secondary_zone_boxes.len(), 1);

    assert!(!l.head_zone_centers.contains_key(&1));
    check_point(l.head_zone_centers[&0], 50.0, 50.0);
    check_point(l.head_zone_centers[&2], 50.0, 150.0);
    check_point(l.head_zone_centers[&3], 150.0, 150.0);

    assert_eq!(l.collision_zones.len(), 1);
    check_box_xy(l.collision_zones[0], 0.0, 96.0, 200.0, 100.0);
}

// tests/libslic3r/test_imex_zones.cpp:311
#[test]
fn inactive_tools() {
    let p = Printer {
        gantry_count: 1,
        tools_per_gantry: 3,
        active_tools: "0:P,2:M",
        clearance_x: 5.0,
        ..Printer::default()
    };
    let l = layout(p, MODE, "");

    assert!(l.primary_zone_box.is_some());
    check_rect(l.primary_zone_box.unwrap(), 0.0, 0.0, 100.0, 200.0);
    near(l.primary_zone_box.unwrap().max[0] - l.primary_zone_box.unwrap().min[0], 100.0);

    assert_eq!(l.mirror_zones.len(), 1);
    check_rect(l.mirror_zones[0], 100.0, 0.0, 200.0, 200.0);

    assert_eq!(l.head_zone_centers.len(), 2);
    check_point(l.head_zone_centers[&0], 50.0, 100.0);
    check_point(l.head_zone_centers[&2], 150.0, 100.0);

    assert_eq!(l.collision_zones.len(), 1);
    check_box_xy(l.collision_zones[0], 95.0, 0.0, 100.0, 200.0);
}

// tests/libslic3r/test_imex_zones.cpp:340
#[test]
fn plate_mode_priority() {
    let p = Printer { gantry_count: 1, tools_per_gantry: 2, active_tools: "0:P,1:M", ..Printer::default() };
    {
        let l = layout(p, PRIMARY, MODE);
        assert!(l.primary_zone_box.is_some());
        check_rect(l.primary_zone_box.unwrap(), 0.0, 0.0, 100.0, 200.0);
    }

    {
        let l = layout(p, MODE, "no-such-mode");
        assert!(l.primary_zone_box.is_some());
        check_rect(l.primary_zone_box.unwrap(), 0.0, 0.0, 100.0, 200.0);
    }

    {
        assert!(is_empty(&layout(p, PRIMARY, "")));
        assert!(is_empty(&layout(p, PRIMARY, PRIMARY)));
    }
}

// tests/libslic3r/test_imex_zones.cpp:367
#[test]
fn empty_layout() {
    let base = Printer { gantry_count: 1, tools_per_gantry: 2, active_tools: "0:P,1:M", ..Printer::default() };
    {
        let mut p = base;
        p.is_imex = false;
        assert!(is_empty(&layout(p, MODE, "")));
    }

    {
        assert!(is_empty(&layout(base, "", "")));
    }

    {
        let mut p = base;
        p.gantry_count = 1;
        p.tools_per_gantry = 1;
        p.active_tools = "0:P";
        assert!(is_empty(&layout(p, MODE, "")));
    }

    {
        assert!(is_empty(&layout(base, "carried-over-mode", "")));
    }

    {
        let mut p = base;
        p.active_tools = "";
        assert!(is_empty(&layout(p, MODE, "")));
    }
}

// tests/libslic3r/test_imex_zones.cpp:405
#[test]
fn primary_off_grid() {
    let p = Printer {
        gantry_count: 1,
        tools_per_gantry: 2,
        active_tools: "3:P,0:M",
        clearance_x: 5.0,
        margin: 2.0,
        ..Printer::default()
    };
    let l = layout(p, MODE, "");

    assert!(is_empty(&l));

    assert_eq!(l.primary_head, -1);
    assert!(l.primary_zone_box.is_none());
    assert!(l.secondary_zone_boxes.is_empty());
    assert!(l.mirror_zones.is_empty());

    assert!(l.head_zone_centers.is_empty());

    check_point(compute_imex_slice_offset(true, MODE, l.primary_zone_box), 0.0, 0.0);
}

// tests/libslic3r/test_imex_zones.cpp:436
#[test]
fn missing_primary() {
    let p = Printer {
        gantry_count: 1,
        tools_per_gantry: 2,
        active_tools: "0:M,1:M",
        clearance_x: 5.0,
        ..Printer::default()
    };
    assert!(is_empty(&layout(p, MODE, "")));
}

// tests/libslic3r/test_imex_zones.cpp:449
#[test]
fn last_tool_primary() {
    {
        let p = Printer {
            gantry_count: 1,
            tools_per_gantry: 2,
            active_tools: "1:P,0:M",
            clearance_x: 5.0,
            margin: 2.0,
            ..Printer::default()
        };
        let l = layout(p, MODE, "");

        assert_eq!(l.primary_head, 1);
        assert!(l.primary_zone_box.is_some());
        check_rect(l.primary_zone_box.unwrap(), 100.0, 0.0, 200.0, 200.0);

        assert_eq!(l.mirror_zones.len(), 1);
        check_rect(l.mirror_zones[0], 0.0, 0.0, 100.0, 200.0);

        assert_eq!(l.head_zone_centers.len(), 2);
        check_point(l.head_zone_centers[&0], 50.0, 100.0);
        check_point(l.head_zone_centers[&1], 150.0, 100.0);

        assert_eq!(l.collision_zones.len(), 1);
        check_box_xy(l.collision_zones[0], 100.0, 0.0, 105.0, 200.0);
        assert_eq!(l.margin_bands.len(), 1);
        check_rect(l.margin_bands[0], 105.0, 0.0, 107.0, 200.0);
    }

    {
        let p = Printer {
            gantry_count: 2,
            tools_per_gantry: 2,
            active_tools: "3:P,0:M",
            clearance_x: 5.0,
            clearance_y: 5.0,
            ..Printer::default()
        };
        let l = layout(p, MODE, "");

        assert_eq!(l.primary_head, 3);
        assert!(l.primary_zone_box.is_some());
        check_rect(l.primary_zone_box.unwrap(), 100.0, 100.0, 200.0, 200.0);

        assert_eq!(l.mirror_zones.len(), 1);
        check_rect(l.mirror_zones[0], 0.0, 0.0, 100.0, 100.0);

        assert!(l.collision_zones.is_empty());
    }
}

// tests/libslic3r/test_imex_zones.cpp:505
#[test]
fn zero_clearance_or_margin() {
    let mut p = Printer { gantry_count: 1, tools_per_gantry: 2, active_tools: "0:P,1:M", ..Printer::default() };
    {
        let l = layout(p, MODE, "");
        assert!(l.collision_zones.is_empty());
        assert!(l.margin_bands.is_empty());
    }

    {
        p.clearance_x = 5.0;
        let l = layout(p, MODE, "");
        assert_eq!(l.collision_zones.len(), 1);
        assert!(l.margin_bands.is_empty());
    }
}

// tests/libslic3r/test_imex_zones.cpp:528
#[test]
fn aggregate_collision_boundary() {
    for (cols, tools) in [(2, "0:P,1:S,2:M,3:M"), (3, "0:P,1:S,4:M,5:M")] {
        let p = Printer {
            gantry_count: 2,
            tools_per_gantry: cols,
            active_tools: tools,
            clearance_x: 6.0,
            clearance_y: 4.0,
            margin: 2.0,
            ..Printer::default()
        };
        let l = layout(p, MODE, "");

        assert_eq!(l.primary_head, 0);
        assert!(l.primary_zone_box.is_some());
        check_rect(l.primary_zone_box.unwrap(), 0.0, 0.0, 200.0, 100.0);

        assert!(l.copy_zones.is_empty());
        assert_eq!(l.mirror_zones.len(), 1);
        check_rect(l.mirror_zones[0], 0.0, 100.0, 200.0, 200.0);
        assert_eq!(l.secondary_zone_boxes.len(), 1);
        check_box_xy(l.secondary_zone_boxes[0], 0.0, 100.0, 200.0, 200.0);

        assert_eq!(l.collision_zones.len(), 1);
        check_box_xy(l.collision_zones[0], 0.0, 96.0, 200.0, 100.0);

        assert_eq!(l.margin_bands.len(), 1);
        check_rect(l.margin_bands[0], 0.0, 94.0, 200.0, 96.0);
    }
}
