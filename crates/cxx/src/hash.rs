//! `std::hash`: FNV-1a over the bytes of every value in Microsoft's STL. In libstdc++ and libc++ an integer is its own
//! hash. Other values go through MurmurHash64A in libstdc++, while libc++ uses CityHash64 for strings and the bits of a
//! `double` (`__functional/hash.h`).
use crate::{LIBRARY, Library};

/// Of a string, or in Microsoft's STL of the bytes of any value.
pub fn bytes(data: &[u8]) -> u64 {
    match LIBRARY {
        Library::Microsoft => {
            return data.iter().fold(14695981039346656037, |h, &b| (h ^ u64::from(b)).wrapping_mul(1099511628211));
        }
        Library::Llvm => return city(data),
        Library::Gnu => {}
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
    match LIBRARY {
        Library::Microsoft => bytes(&x.to_le_bytes()),
        _ if x == 0. => 0,
        Library::Llvm => x.to_bits(),
        Library::Gnu => bytes(&x.to_le_bytes()),
    }
}
/// Of an `int`, or an enumeration without another type.
pub fn int(x: i32) -> u64 {
    if LIBRARY == Library::Microsoft { bytes(&x.to_le_bytes()) } else { x as u64 }
}
/// Of a `coord_t`, `size_t` or another integer of 64 bits.
pub fn long(x: i64) -> u64 {
    if LIBRARY == Library::Microsoft { bytes(&x.to_le_bytes()) } else { x as u64 }
}
/// Of a `bool` or `unsigned char`.
pub fn byte(x: u8) -> u64 {
    if LIBRARY == Library::Microsoft { bytes(&[x]) } else { u64::from(x) }
}

/// CityHash64 as in libc++ (`__murmur2_or_cityhash`).
fn city(s: &[u8]) -> u64 {
    const K0: u64 = 0xc3a5c85c97cb3127;
    const K1: u64 = 0xb492b66fbe98f273;
    const K2: u64 = 0x9ae16a3b2f90404f;
    const K3: u64 = 0xc949d7c7509e6557;
    let len = s.len();
    let n = len as u64;
    let at = |i: usize| u64::from_le_bytes(s[i..i + 8].try_into().unwrap());
    let half = |i: usize| u32::from_le_bytes(s[i..i + 4].try_into().unwrap());
    let rotate = |x: u64, shift: u32| x.rotate_right(shift);
    let mix = |x: u64| x ^ (x >> 47);
    let join = |u: u64, v: u64| {
        const MUL: u64 = 0x9ddfea08eb382d69;
        let a = mix((u ^ v).wrapping_mul(MUL));
        mix((v ^ a).wrapping_mul(MUL)).wrapping_mul(MUL)
    };
    let add = |values: &[u64]| values.iter().fold(0u64, |a, &b| a.wrapping_add(b));
    match len {
        0 => K2,
        1..=3 => {
            let y = u32::from(s[0]) + (u32::from(s[len >> 1]) << 8);
            let z = len as u32 + (u32::from(s[len - 1]) << 2);
            mix(u64::from(y).wrapping_mul(K2) ^ u64::from(z).wrapping_mul(K3)).wrapping_mul(K2)
        }
        // The shift is one of 32 bits.
        4..=8 => join(n + u64::from(half(0) << 3), u64::from(half(len - 4))),
        9..=16 => {
            let b = at(len - 8);
            join(at(0), rotate(b.wrapping_add(n), len as u32)) ^ b
        }
        17..=32 => {
            let a = at(0).wrapping_mul(K1);
            let b = at(8);
            let c = at(len - 8).wrapping_mul(K2);
            let d = at(len - 16).wrapping_mul(K0);
            join(
                add(&[rotate(a.wrapping_sub(b), 43), rotate(c, 30), d]),
                add(&[a, rotate(b ^ K3, 20), n]).wrapping_sub(c),
            )
        }
        33..=64 => {
            let mut z = at(24);
            let mut a = at(0).wrapping_add(n.wrapping_add(at(len - 16)).wrapping_mul(K0));
            let mut b = rotate(a.wrapping_add(z), 52);
            let mut c = rotate(a, 37);
            a = a.wrapping_add(at(8));
            c = c.wrapping_add(rotate(a, 7));
            a = a.wrapping_add(at(16));
            let vf = a.wrapping_add(z);
            let vs = add(&[b, rotate(a, 31), c]);
            a = at(16).wrapping_add(at(len - 32));
            z = z.wrapping_add(at(len - 8));
            b = rotate(a.wrapping_add(z), 52);
            c = rotate(a, 37);
            a = a.wrapping_add(at(len - 24));
            c = c.wrapping_add(rotate(a, 7));
            a = a.wrapping_add(at(len - 16));
            let wf = a.wrapping_add(z);
            let ws = add(&[b, rotate(a, 31), c]);
            let r = mix(vf.wrapping_add(ws).wrapping_mul(K2).wrapping_add(wf.wrapping_add(vs).wrapping_mul(K0)));
            mix(r.wrapping_mul(K0).wrapping_add(vs)).wrapping_mul(K2)
        }
        _ => {
            // `__weak_hash_len_32_with_seeds` of the 32 bytes at `i`.
            let weak = |i: usize, a: u64, b: u64| {
                let z = at(i + 24);
                let a = a.wrapping_add(at(i));
                let b = rotate(add(&[b, a, z]), 21);
                let c = a;
                let a = add(&[a, at(i + 8), at(i + 16)]);
                (a.wrapping_add(z), add(&[b, rotate(a, 44), c]))
            };
            let mut x = at(len - 40);
            let mut y = at(len - 16).wrapping_add(at(len - 56));
            let mut z = join(at(len - 48).wrapping_add(n), at(len - 24));
            let mut v = weak(len - 64, n, z);
            let mut w = weak(len - 32, y.wrapping_add(K1), x);
            x = x.wrapping_mul(K1).wrapping_add(at(0));
            for i in (0..(len - 1) / 64).map(|i| 64 * i) {
                x = rotate(add(&[x, y, v.0, at(i + 8)]), 37).wrapping_mul(K1);
                y = rotate(add(&[y, v.1, at(i + 48)]), 42).wrapping_mul(K1);
                x ^= w.1;
                y = add(&[y, v.0, at(i + 40)]);
                z = rotate(z.wrapping_add(w.0), 33).wrapping_mul(K1);
                v = weak(i, v.1.wrapping_mul(K1), x.wrapping_add(w.0));
                w = weak(i + 32, z.wrapping_add(w.1), y.wrapping_add(at(i + 16)));
                std::mem::swap(&mut z, &mut x);
            }
            join(add(&[join(v.0, w.0), mix(y).wrapping_mul(K1), z]), join(v.1, w.1).wrapping_add(x))
        }
    }
}
