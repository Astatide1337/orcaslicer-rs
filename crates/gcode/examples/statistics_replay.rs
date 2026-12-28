use orca_gcode::statistics::*;
use orca_toolpath::ExtrusionRole::*;
use std::io::Read;
fn replay(s: &str) -> String {
    let mut lines = s.lines();
    let mut a = lines.next().unwrap().split_whitespace();
    let mut stats = Statistics {
        time: a.next().unwrap().parse().unwrap(),
        prepare_time: a.next().unwrap().parse().unwrap(),
        travel_distance: a.next().unwrap().parse().unwrap(),
        filament_changes: a.next().unwrap().parse().unwrap(),
        ..Default::default()
    };
    for vec in [&mut stats.diameters, &mut stats.densities, &mut stats.costs] {
        *vec = lines.next().unwrap().split_whitespace().skip(1).map(|s| s.parse().unwrap()).collect();
    }
    for map in [&mut stats.total, &mut stats.model, &mut stats.support, &mut stats.prime_tower, &mut stats.flush] {
        let mut a = lines.next().unwrap().split_whitespace().skip(1);
        while let Some(k) = a.next() {
            map.insert(k.parse().unwrap(), a.next().unwrap().parse().unwrap());
        }
    }
    let n = lines.next().unwrap().parse::<usize>().unwrap();
    for s in lines.by_ref().take(n) {
        let mut a = s.splitn(6, ' ');
        stats.objects.push(ObjectUsage {
            instance: a.next().unwrap().parse().unwrap(),
            volume: a.next().unwrap().parse().unwrap(),
            mass: a.next().unwrap().parse().unwrap(),
            support_volume: a.next().unwrap().parse().unwrap(),
            support_mass: a.next().unwrap().parse().unwrap(),
            name: a.next().unwrap().to_owned(),
        });
    }
    let roles = [
        None,
        Perimeter,
        ExternalPerimeter,
        OverhangPerimeter,
        InternalInfill,
        SolidInfill,
        TopSolidInfill,
        BottomSurface,
        Ironing,
        BridgeInfill,
        InternalBridgeInfill,
        GapFill,
        Skirt,
        Brim,
        SupportMaterial,
        SupportMaterialInterface,
        SupportTransition,
        WipeTower,
        Custom,
        Mixed,
    ];
    stats.json(lines.map(|s| {
        let mut a = s.split_whitespace();
        let layer = a.next().unwrap().parse().unwrap();
        let kind = a.next().unwrap();
        MoveUsage {
            layer,
            travel: kind == "8",
            extrusion: kind == "10",
            role: roles[a.next().unwrap().parse::<usize>().unwrap()],
            tool: a.next().unwrap().parse().unwrap(),
            z: a.next().unwrap().parse().unwrap(),
            delta_e: a.next().unwrap().parse().unwrap(),
            time: a.next().unwrap().parse().unwrap(),
            internal_only: a.next().unwrap() == "1",
        }
    }))
}
fn main() {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).unwrap();
    print!("{}", replay(&s));
}
#[test]
fn statistics() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/stats.txt")),
        include_str!("../../../oracle/gcode/stats.json")
    );
}
