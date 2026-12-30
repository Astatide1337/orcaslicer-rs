//! Linux region identifiers in Print::export_cached_data.
//! PrintRegionConfig::hash combines the member hashes in declaration order.
use orca_config::{FloatOrPercent, Value, static_config::PrintRegionConfig};
use orca_cxx::hash::{byte, bytes, double, int};

// boost::hash_combine (Boost 1.84).
fn combine(seed: u64, value: u64) -> u64 {
    const M: u64 = 0xe9846af9b1a615d;
    let mut x = seed.wrapping_add(0x9e3779b9).wrapping_add(value);
    x = (x ^ (x >> 32)).wrapping_mul(M);
    x = (x ^ (x >> 32)).wrapping_mul(M);
    x ^ (x >> 28)
}
fn percent(x: FloatOrPercent) -> u64 {
    double(x.value) ^ if x.percent { 0x9e3779b9 } else { 0 }
}
pub(super) fn region(c: &PrintRegionConfig) -> u64 {
    use Value::*;
    PrintRegionConfig::DECLARATION_ORDER.iter().fold(0, |seed, k| {
        let h = match c.option(k).unwrap().value {
            Float(x) | Percent(x) => double(x),
            FloatOrPercent(x) => percent(x),
            Bool(x) => byte(x.into()),
            Enum(x) | Int(x) => int(x),
            String(x) => bytes(x.as_bytes()),
            Ints(v) | Enums(v) => v.into_iter().map(int).fold(0, combine),
            Bools(v) => v.into_iter().map(byte).fold(0, combine),
            Strings(v) => v.iter().map(|x| bytes(x.as_bytes())).fold(0, combine),
            Floats(v) | Percents(v) => v.into_iter().map(double).fold(0, combine),
            FloatsOrPercents(v) => v.into_iter().map(percent).fold(0, combine),
            _ => unreachable!("no point or nested list options in PrintRegionConfig"),
        };
        let next = combine(seed, h);
        // These two static members have no setting definition, so the
        // generated configuration omits them. The visitor still hashes
        // ironing_direction (0.0) and wall_infill_order (enum value 0).
        match *k {
            "ironing_inset" => combine(next, double(0.)),
            "wipe_before_external_loop" => combine(next, int(0)),
            _ => next,
        }
    })
}
