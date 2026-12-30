//! The generators of the C++ library with its distributions, `std::shuffle` and `std::sample`.
use crate::{LIBRARY, Library};

/// The next value of a generator with all numbers of `BITS` bits, and an even choice from `0..n` as by
/// `std::uniform_int_distribution`: the method of Lemire in libstdc++ and Microsoft's STL, while libc++ takes as many
/// low bits as `n` needs and draws again if they are too large (`__random/uniform_int_distribution.h`).
pub trait Engine {
    const BITS: u32;
    fn draw(&mut self) -> u64;
    fn below(&mut self, n: usize) -> usize {
        let n = n as u64;
        if LIBRARY == Library::Llvm {
            return independent_bits(self, n) as usize;
        }
        let mask = u64::MAX >> (64 - Self::BITS);
        let threshold = (mask - n + 1) % n;
        loop {
            let product = u128::from(self.draw()) * u128::from(n);
            if product as u64 & mask >= threshold {
                return (product >> Self::BITS) as usize;
            }
        }
    }
    /// `std::generate_canonical` for a double, on which `std::uniform_real_distribution` is based.
    fn canonical(&mut self) -> f64 {
        let low = self.draw();
        let all = if Self::BITS == 64 { low } else { low | self.draw() << 32 };
        if LIBRARY == Library::Microsoft {
            return (all >> 11) as f64 / (1u64 << 53) as f64;
        }
        // libstdc++ and libc++ add the parts as doubles.
        let sum = if Self::BITS == 64 { all as f64 } else { low as f64 + (all >> 32) as f64 * 4294967296. };
        let unit = sum / 18446744073709551616.;
        // libc++ can return 1.
        if LIBRARY == Library::Llvm { unit } else { unit.min(1f64.next_down()) }
    }
}

/// libc++'s `__independent_bits_engine` with the rejection of its distribution, for a generator of 32 or 64 bits.
fn independent_bits<E: Engine + ?Sized>(rng: &mut E, n: u64) -> u64 {
    if n == 1 {
        return 0;
    }
    let width = u64::BITS - (n - 1).leading_zeros();
    let low = |x: u64, bits: u32| x & (u64::MAX >> (64 - bits));
    loop {
        let x = if width <= E::BITS {
            low(rng.draw(), width)
        } else {
            // Two draws, the second with the bit that is left over.
            let (first, second) = (width / 2, width - width / 2);
            let high = low(rng.draw(), first);
            high << second | low(rng.draw(), second)
        };
        if x < n {
            return x;
        }
    }
}

/// `_Rng_from_urng` of Microsoft's STL, which `std::shuffle` and `std::sample` use.
fn index(rng: &mut impl Engine, n: usize) -> usize {
    fn get<E: Engine>(rng: &mut E, n: u64) -> usize {
        if n == 1 {
            return 0;
        }
        let mask = u64::MAX >> (64 - E::BITS);
        debug_assert!(n - 1 <= mask);
        loop {
            let x = rng.draw();
            if x / n < mask / n || mask % n == n - 1 {
                return (x % n) as usize;
            }
        }
    }
    get(rng, n as u64)
}

pub fn shuffle<T, E: Engine>(items: &mut [T], rng: &mut E) {
    if LIBRARY == Library::Llvm {
        for i in 0..items.len().saturating_sub(1) {
            let j = rng.below(items.len() - i);
            items.swap(i, i + j);
        }
        return;
    }
    if LIBRARY == Library::Microsoft {
        for i in 1..items.len() {
            let j = index(rng, i + 1);
            items.swap(i, j);
        }
        return;
    }
    // libstdc++ draws two positions at once if the product of both fits the generator.
    if E::BITS == 32 && items.len() > 65535 {
        return (1..items.len()).for_each(|i| items.swap(i, rng.below(i + 1)));
    }
    let mut i = 1;
    if items.len().is_multiple_of(2) && !items.is_empty() {
        items.swap(i, rng.below(2));
        i += 1;
    }
    while i < items.len() {
        let n = i + 2;
        let x = rng.below((i + 1) * n);
        items.swap(i, x / n);
        items.swap(i + 1, x % n);
        i += 2;
    }
}

/// The positions that `std::sample` chooses from `0..n`, in ascending order.
pub fn sample(n: usize, mut count: usize, rng: &mut impl Engine) -> Vec<usize> {
    let mut out = vec![];
    if LIBRARY == Library::Llvm {
        for i in 0..n {
            if count == 0 {
                break;
            }
            if rng.below(n - i) < count {
                count -= 1;
                out.push(i)
            }
        }
        return out;
    }
    if LIBRARY == Library::Microsoft {
        // It draws for every element, even after the last one is chosen.
        for i in 0..n {
            if index(rng, n - i) < count {
                count -= 1;
                out.push(i)
            }
        }
        return out;
    }
    count = count.min(n);
    // Here two draws are joined only if the largest product fits the generator.
    let mut left = n;
    let paired = n <= 65535;
    while count > 0 {
        let (first, second) = if paired && left > 1 {
            let pair = rng.below(left * (left - 1));
            (pair / (left - 1), Some(pair % (left - 1)))
        } else {
            (rng.below(left), None)
        };
        for i in std::iter::once(first).chain(second) {
            if i < count {
                out.push(n - left);
                count -= 1;
                if count == 0 {
                    break;
                }
            }
            left -= 1;
        }
    }
    out
}

/// `std::mt19937`.
pub struct Mt19937 {
    state: [u32; 624],
    index: usize,
}
impl Default for Mt19937 {
    fn default() -> Self {
        Self::new(5489)
    }
}
impl Mt19937 {
    pub fn new(seed: u32) -> Self {
        let mut state = [seed; 624];
        for i in 1..624 {
            let x = state[i - 1];
            state[i] = 1812433253u32.wrapping_mul(x ^ (x >> 30)).wrapping_add(i as u32)
        }
        Self { state, index: 624 }
    }
    /// `std::uniform_real_distribution<double>(a, b)`
    pub fn real(&mut self, a: f64, b: f64) -> f64 {
        self.canonical() * (b - a) + a
    }
    /// `std::uniform_int_distribution<int>(a, b)`
    pub fn integer(&mut self, a: i32, b: i32) -> i32 {
        match b.wrapping_sub(a).wrapping_add(1) as u32 {
            // All numbers of the type: libc++ returns the draw as it is.
            0 if LIBRARY == Library::Llvm => self.draw() as i32,
            0 => a.wrapping_add(self.draw() as i32),
            width => a.wrapping_add(self.below(width as usize) as i32),
        }
    }
}
impl Engine for Mt19937 {
    const BITS: u32 = 32;
    fn draw(&mut self) -> u64 {
        if self.index == 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x80000000) | (self.state[(i + 1) % 624] & 0x7fffffff);
                self.state[i] = self.state[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908b0df } else { 0 };
            }
            self.index = 0;
        }
        let mut x = self.state[self.index];
        self.index += 1;
        x ^= x >> 11;
        x ^= (x << 7) & 0x9d2c5680;
        x ^= (x << 15) & 0xefc60000;
        u64::from(x ^ (x >> 18))
    }
}

/// `std::mt19937_64`.
pub struct Mt19937_64 {
    state: [u64; 312],
    index: usize,
}
impl Mt19937_64 {
    pub fn new(seed: u64) -> Self {
        let mut state = [seed; 312];
        for i in 1..312 {
            let x = state[i - 1];
            state[i] = 6364136223846793005u64.wrapping_mul(x ^ (x >> 62)).wrapping_add(i as u64)
        }
        Self { state, index: 0 }
    }
}
impl Engine for Mt19937_64 {
    const BITS: u32 = 64;
    fn draw(&mut self) -> u64 {
        let i = self.index;
        let j = (i + 1) % 312;
        let bits = (self.state[i] & !0x7fffffff) | (self.state[j] & 0x7fffffff);
        let mut x = self.state[(i + 156) % 312] ^ (bits >> 1) ^ if bits & 1 == 1 { 0xb5026f5aa96619e9 } else { 0 };
        self.state[i] = x;
        self.index = j;
        x ^= (x >> 29) & 0x5555555555555555;
        x ^= (x << 17) & 0x71d67fffeda60000;
        x ^= (x << 37) & 0xfff7eee000000000;
        x ^ (x >> 43)
    }
}
