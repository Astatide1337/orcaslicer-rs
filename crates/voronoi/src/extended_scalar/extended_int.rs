// SPDX-License-Identifier:BSL-1.0

// Boost.Polygon library detail/voronoi_ctypes.hpp

//          Copyright Andrii Sydorchuk 2010-2012.
// Distributed under the Boost Software License, Version 1.0.
//    (See accompanying file LICENSE_1_0.txt or copy at
//          http://www.boost.org/LICENSE_1_0.txt)

// See http://www.boost.org for updates, documentation, and revision history of C++ code..

// Ported from C++ boost 1.76.0 to Rust in 2020/2021 by Eadf (github.com/eadf)

//! Utilities for big integers. Supports next set of arithmetic operations: +, -, *.
//!
//! Boost calculates with chunks of 32 bits and rounds its numbers to the first three chunks. Subtraction can leave chunks
//! that are zero in front, which then count too. So `size` is the number of chunks as Boost has it, while the
//! calculation uses words of 64 bits.

use crate::cast;
use num_traits::PrimInt as InputType;
use num_traits::{One, Zero};
use smallvec::SmallVec;
use std::cmp::Ordering;
use std::fmt;
use std::ops;

/// Stack allocated big integer class.
/// Supports next set of arithmetic operations: +, -, *.
/// Ported from voronoi_ctypes.hpp
#[derive(Clone, Default)]
pub struct ExtendedInt {
    /// The smallest word first. Everything from chunk `size` on is zero.
    words: SmallVec<[u64; 8]>,
    size: usize,
    negative: bool,
}

impl<I: InputType> From<I> for ExtendedInt {
    #[inline]
    fn from(that: I) -> Self {
        let that = cast::<I, i64>(that);
        let value = that.unsigned_abs();
        match value {
            0 => Self::default(),
            _ => Self {
                words: SmallVec::from_buf_and_len([value, 0, 0, 0, 0, 0, 0, 0], 1),
                size: 1 + usize::from(value >> 32 != 0),
                negative: that < 0,
            },
        }
    }
}

impl One for ExtendedInt {
    #[inline]
    fn one() -> Self {
        Self::from(1_i32)
    }
}

impl Zero for ExtendedInt {
    #[inline]
    fn zero() -> Self {
        Self::default()
    }
    #[inline]
    fn is_zero(&self) -> bool {
        self.size == 0
    }
}

fn chunk(words: &[u64], i: usize) -> u32 {
    words.get(i / 2).map_or(0, |w| (w >> (32 * (i % 2))) as u32)
}

impl ExtendedInt {
    /// Return the mantissa and exponent components of this integer.
    /// `value` ≈ `mantissa` * 2^`exponent`
    pub fn p(&self) -> (f64, i32) {
        let first = self.size.saturating_sub(3);
        let mut value =
            (first..self.size).rev().fold(0., |sum, i| sum * 4294967296. + f64::from(chunk(&self.words, i)));
        if self.is_neg() {
            value = -value;
        }
        (value, first as i32 * 32)
    }

    #[inline(always)]
    pub fn is_pos(&self) -> bool {
        self.size > 0 && !self.negative
    }

    #[inline(always)]
    pub fn is_neg(&self) -> bool {
        self.size > 0 && self.negative
    }

    #[inline(always)]
    pub fn is_zero(&self) -> bool {
        self.size == 0
    }

    #[inline(always)]
    /// converts to f64
    pub fn d(&self) -> f64 {
        let p = self.p();
        libm::ldexp(p.0, p.1)
    }

    fn sum(&self, that: &Self, minus: bool) -> Self {
        let sign = that.negative ^ minus;
        if self.size == 0 {
            return Self { negative: sign, ..that.clone() };
        }
        if that.size == 0 {
            return self.clone();
        }
        let mut out = if self.negative == sign { self.add(that) } else { self.subtract(that) };
        out.negative ^= self.negative;
        out
    }

    /// The sum of both amounts.
    fn add(&self, that: &Self) -> Self {
        let (long, short) = if self.size < that.size { (that, self) } else { (self, that) };
        let mut words = long.words.clone();
        let mut carry = false;
        for (i, w) in words.iter_mut().enumerate() {
            let add = short.words.get(i).copied().unwrap_or(0);
            if i >= short.words.len() && !carry {
                break;
            }
            let (x, a) = w.overflowing_add(add);
            let (x, b) = x.overflowing_add(u64::from(carry));
            *w = x;
            carry = a || b;
        }
        if carry {
            words.push(1);
        }
        let size = long.size + usize::from(chunk(&words, long.size) != 0);
        Self { words, size, negative: false }
    }

    /// The difference of both amounts.
    fn subtract(&self, that: &Self) -> Self {
        let (mut a, mut b, mut size) = (self, that, self.size);
        let mut negative = false;
        match self.size.cmp(&that.size) {
            Ordering::Greater => {}
            Ordering::Less => {
                (a, b, size) = (that, self, that.size);
                negative = true;
            }
            Ordering::Equal => {
                let Some(i) = (0..a.words.len()).rev().find(|&i| a.words[i] != b.words[i]) else {
                    return Self::default();
                };
                size = 2 * i + 1 + usize::from(a.words[i] >> 32 != b.words[i] >> 32);
                if a.words[i] < b.words[i] {
                    (a, b) = (b, a);
                    negative = true;
                }
            }
        }
        // A number with zeros in front can be the smaller one, and then the result wraps around as in Boost.
        let count = size.div_ceil(2);
        let mut words: SmallVec<[u64; 8]> = SmallVec::from_slice(&a.words[..count]);
        let mut borrow = false;
        for (i, w) in words.iter_mut().enumerate() {
            let (x, a) = w.overflowing_sub(b.words.get(i).copied().unwrap_or(0));
            let (x, b) = x.overflowing_sub(u64::from(borrow));
            *w = x;
            borrow = a || b;
        }
        if size % 2 == 1 {
            words[count - 1] &= 0xFFFF_FFFF;
        }
        if chunk(&words, size - 1) == 0 {
            size -= 1;
            words.truncate(size.div_ceil(2));
        }
        Self { words, size, negative }
    }

    fn product(&self, that: &Self) -> Self {
        if self.size == 0 || that.size == 0 {
            return Self::default();
        }
        let mut words: SmallVec<[u64; 8]> = SmallVec::from_elem(0, self.words.len() + that.words.len());
        for (i, &x) in self.words.iter().enumerate() {
            let mut carry = 0u64;
            for (dst, &y) in words[i..].iter_mut().zip(&that.words) {
                let v = u128::from(x) * u128::from(y) + u128::from(*dst) + u128::from(carry);
                *dst = v as u64;
                carry = (v >> 64) as u64;
            }
            words[i + that.words.len()] = carry;
        }
        let mut size = self.size + that.size;
        size -= usize::from(chunk(&words, size - 1) == 0);
        words.truncate(size.div_ceil(2));
        Self { words, size, negative: self.negative ^ that.negative }
    }
}

macro_rules! operator {
    ($trait:ident, $method:ident, |$a:ident, $b:ident| $value:expr) => {
        impl ops::$trait<&ExtendedInt> for &ExtendedInt {
            type Output = ExtendedInt;
            fn $method(self, that: &ExtendedInt) -> ExtendedInt {
                let ($a, $b) = (self, that);
                $value
            }
        }
        impl ops::$trait<&ExtendedInt> for ExtendedInt {
            type Output = ExtendedInt;
            fn $method(self, that: &ExtendedInt) -> ExtendedInt {
                ops::$trait::$method(&self, that)
            }
        }
        impl ops::$trait for ExtendedInt {
            type Output = ExtendedInt;
            fn $method(self, that: ExtendedInt) -> ExtendedInt {
                ops::$trait::$method(&self, &that)
            }
        }
    };
}
operator!(Add, add, |a, b| a.sum(b, false));
operator!(Sub, sub, |a, b| a.sum(b, true));
operator!(Mul, mul, |a, b| a.product(b));

impl ops::Mul<i32> for ExtendedInt {
    type Output = ExtendedInt;
    fn mul(self, that: i32) -> ExtendedInt {
        self.product(&ExtendedInt::from(that))
    }
}

impl ops::Neg for ExtendedInt {
    type Output = Self;
    /// Negates the value of `self`
    fn neg(mut self) -> Self {
        self.negative ^= true;
        self
    }
}

impl fmt::Debug for ExtendedInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.0}", self.d())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_bigint::BigInt;

    fn value(x: &ExtendedInt) -> BigInt {
        let sum = x.words.iter().rev().fold(BigInt::ZERO, |sum, &w| (sum << 64) + w);
        if x.negative { -sum } else { sum }
    }
    #[test]
    fn numbers_agree_with_another_library() {
        let mut state = 3u64;
        let mut random = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            state >> 20
        };
        let mut pool: Vec<_> = [0i64, 1, -1, 0xFFFF_FFFF, 1 << 32, i64::MIN + 1].map(ExtendedInt::from).into();
        for _ in 0..20000 {
            let i = random() as usize % pool.len();
            let j = random() as usize % pool.len();
            let (a, b) = (&pool[i], &pool[j]);
            let (x, y) = (value(a), value(b));
            // Zeros in front of the larger number would make the difference wrap around, as in Boost.
            let full = |n: &ExtendedInt| n.size == 0 || chunk(&n.words, n.size - 1) != 0;
            let (new, expected) = match random() % 3 {
                0 if full(a) && full(b) => (a + b, x + y),
                1 if full(a) && full(b) => (a - b, x - y),
                _ => (a * b, x * y),
            };
            assert_eq!(value(&new), expected);
            assert!(new.words.len() == new.size.div_ceil(2) && (0..3).all(|k| chunk(&new.words, new.size + k) == 0));
            if new.size > 20 || pool.len() > 200 {
                pool[i] = ExtendedInt::from(random() as i64 - (1 << 43));
            } else {
                pool.push(new);
            }
        }
    }
}
