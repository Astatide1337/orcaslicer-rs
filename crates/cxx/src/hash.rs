//! `std::hash`: FNV-1a over the bytes of every value in Microsoft's STL; in libstdc++ an integer is its own hash and
//! other values go through MurmurHash64A.
use crate::MSVC;

/// Of a string, or in Microsoft's STL of the bytes of any value.
pub fn bytes(data: &[u8]) -> u64 {
    if MSVC {
        return data.iter().fold(14695981039346656037, |h, &b| (h ^ u64::from(b)).wrapping_mul(1099511628211));
    }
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
pub fn double(x: f64) -> u64 {
    // Both zeros are equal, so they have the same hash.
    let x = if x == 0. { 0. } else { x };
    if !MSVC && x == 0. { 0 } else { bytes(&x.to_le_bytes()) }
}
/// Of an `int`, or an enumeration without another type.
pub fn int(x: i32) -> u64 {
    if MSVC { bytes(&x.to_le_bytes()) } else { x as u64 }
}
/// Of a `coord_t`, `size_t` or another integer of 64 bits.
pub fn long(x: i64) -> u64 {
    if MSVC { bytes(&x.to_le_bytes()) } else { x as u64 }
}
/// Of a `bool` or `unsigned char`.
pub fn byte(x: u8) -> u64 {
    if MSVC { bytes(&[x]) } else { u64::from(x) }
}
