//! Linux region identifiers in Print::export_cached_data.
//! PrintRegionConfig::hash combines the member hashes in declaration order.
use orca_config::{FloatOrPercent, Value, static_config::PrintRegionConfig};

// libstdc++ _Hash_bytes on the reference's 64-bit Linux build.
fn bytes(data: &[u8]) -> u64 {
    const M: u64 = 0xc6a4a7935bd1e995;
    let mut h = 0xc70f6907 ^ (data.len() as u64).wrapping_mul(M);
    let mut chunks = data.chunks_exact(8);
    for a in &mut chunks {
        let x = u64::from_le_bytes(a.try_into().unwrap()).wrapping_mul(M);
        h = (h ^ (x ^ (x >> 47)).wrapping_mul(M)).wrapping_mul(M);
    }
    let rest = chunks.remainder();
    if !rest.is_empty() {
        let mut tail = [0; 8];
        tail[..rest.len()].copy_from_slice(rest);
        h = (h ^ u64::from_le_bytes(tail)).wrapping_mul(M);
    }
    h = (h ^ (h >> 47)).wrapping_mul(M);
    h ^ (h >> 47)
}

// boost::hash_combine (Boost 1.84).
fn combine(seed: u64, value: u64) -> u64 {
    const M: u64 = 0xe9846af9b1a615d;
    let mut x = seed.wrapping_add(0x9e3779b9).wrapping_add(value);
    x = (x ^ (x >> 32)).wrapping_mul(M);
    x = (x ^ (x >> 32)).wrapping_mul(M);
    x ^ (x >> 28)
}
fn number(x: f64) -> u64 {
    if x == 0. { 0 } else { bytes(&x.to_le_bytes()) }
}
fn percent(x: FloatOrPercent) -> u64 {
    number(x.value) ^ if x.percent { 0x9e3779b9 } else { 0 }
}
pub(super) fn region(c: &PrintRegionConfig) -> u64 {
    use Value::*;
    PrintRegionConfig::DECLARATION_ORDER.iter().fold(0, |seed, k| {
        let h = match c.option(k).unwrap().value {
            Float(x) | Percent(x) => number(x),
            FloatOrPercent(x) => percent(x),
            Bool(x) => u64::from(x),
            Enum(x) | Int(x) => x as u64,
            String(x) => bytes(x.as_bytes()),
            Ints(v) | Enums(v) => v.into_iter().map(|x| x as u64).fold(0, combine),
            Bools(v) => v.into_iter().map(u64::from).fold(0, combine),
            Strings(v) => v.iter().map(|x| bytes(x.as_bytes())).fold(0, combine),
            Floats(v) | Percents(v) => v.into_iter().map(number).fold(0, combine),
            FloatsOrPercents(v) => v.into_iter().map(percent).fold(0, combine),
            _ => unreachable!("no point or nested list options in PrintRegionConfig"),
        };
        let next = combine(seed, h);
        // These two static members have no setting definition, so the
        // generated configuration omits them. The visitor still hashes
        // ironing_direction (0.0) and wall_infill_order (enum value 0).
        match *k {
            "ironing_inset" | "wipe_before_external_loop" => combine(next, 0),
            _ => next,
        }
    })
}
