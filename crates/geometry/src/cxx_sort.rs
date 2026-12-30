//! `std::sort` of the C++ library, see `orca_clipper2::cxx_sort`. Equal-key order selects non-manifold
//! neighbours and the next edge at a vertex shared by several contours.
use orca_clipper2::cxx_sort::{LIBRARY, Library, llvm, msvc};

pub fn sort<T: Copy, K: Ord>(a: &mut [T], key: impl Fn(&T) -> K + Copy) {
    sort_by(a, |x, y| key(x) < key(y))
}

/// The sequential arrangement comparator has a relative area threshold.
/// Even for short runs, probing the first element before insertion matters.
pub fn sort_by<T: Copy>(a: &mut [T], less: impl Fn(&T, &T) -> bool + Copy) {
    match LIBRARY {
        Library::Microsoft => return msvc::sort(a, &mut |x, y| less(x, y)),
        Library::Llvm => return llvm::sort(a, &mut |x, y| less(x, y)),
        Library::Gnu => {}
    }
    if a.len() < 2 {
        return;
    }
    partition(a, 2 * a.len().ilog2(), less);
    for i in 1..a.len() {
        if i < 16 && less(&a[i], &a[0]) {
            a[..=i].rotate_right(1);
            continue;
        }
        let mut j = i;
        while j > 0 && less(&a[j], &a[j - 1]) {
            a.swap(j, j - 1);
            j -= 1
        }
    }
}
fn partition<T: Copy>(a: &mut [T], depth: u32, less: impl Fn(&T, &T) -> bool + Copy) {
    if a.len() <= 16 {
        return;
    }
    if depth == 0 {
        for i in (0..a.len() / 2).rev() {
            adjust(a, i, less)
        }
        for end in (1..a.len()).rev() {
            a.swap(0, end);
            adjust(&mut a[..end], 0, less)
        }
        return;
    }
    let (x, y, z) = (1, a.len() / 2, a.len() - 1);
    let lt = |i: usize, j: usize| less(&a[i], &a[j]);
    let m = if lt(x, y) {
        if lt(y, z) {
            y
        } else if lt(x, z) {
            z
        } else {
            x
        }
    } else if lt(x, z) {
        x
    } else if lt(y, z) {
        z
    } else {
        y
    };
    a.swap(0, m);
    let pivot = a[0];
    let (mut i, mut j) = (1, a.len());
    loop {
        while i < a.len() && less(&a[i], &pivot) {
            i += 1
        }
        j -= 1;
        while j > 0 && less(&pivot, &a[j]) {
            j -= 1
        }
        if i >= j {
            break;
        }
        a.swap(i, j);
        i += 1
    }
    partition(&mut a[i..], depth - 1, less);
    partition(&mut a[..i], depth - 1, less)
}
fn adjust<T: Copy>(a: &mut [T], top: usize, less: impl Fn(&T, &T) -> bool) {
    let v = a[top];
    let mut i = top;
    while 2 * i + 1 < a.len() {
        let l = 2 * i + 1;
        let child = if l + 1 < a.len() && !less(&a[l + 1], &a[l]) { l + 1 } else { l };
        a[i] = a[child];
        i = child
    }
    while i > top && less(&a[(i - 1) / 2], &v) {
        a[i] = a[(i - 1) / 2];
        i = (i - 1) / 2
    }
    a[i] = v
}
