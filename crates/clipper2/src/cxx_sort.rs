//! The order in which `std::sort` and its relatives leave equal elements. The C++ standard does not say, so the
//! official releases differ: that for Windows uses Microsoft's STL, that for macOS LLVM's libc++ and that for Linux
//! libstdc++ (stl_algo.h and stl_heap.h, ported here). The comparator must give a strict weak ordering.
//!
//! `RUSTFLAGS='--cfg orca_cxx="msvc"'` chooses the order of Windows on any system, `"libcxx"` that of macOS and
//! `"libstdcxx"` that of Linux.
pub mod llvm;
pub mod msvc;
mod stable;
pub use stable::stable_sort_by;
use std::cmp::Ordering;

/// A C++ standard library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Library {
    /// libstdc++
    Gnu,
    /// Microsoft's STL
    Microsoft,
    /// libc++
    Llvm,
}

/// The library of the official release that the program follows.
pub const LIBRARY: Library = if cfg!(orca_cxx = "msvc") {
    Library::Microsoft
} else if cfg!(orca_cxx = "libcxx") {
    Library::Llvm
} else if cfg!(orca_cxx = "libstdcxx") {
    Library::Gnu
} else if cfg!(windows) {
    Library::Microsoft
} else if cfg!(target_os = "macos") {
    Library::Llvm
} else {
    Library::Gnu
};
type Compare<'a, T> = &'a mut dyn FnMut(&T, &T) -> Ordering;

pub fn sort_by<T>(a: &mut [T], mut cmp: impl FnMut(&T, &T) -> Ordering) {
    match LIBRARY {
        Library::Microsoft => return msvc::sort(a, &mut |x, y| cmp(x, y).is_lt()),
        Library::Llvm => return llvm::sort(a, &mut |x, y| cmp(x, y).is_lt()),
        Library::Gnu => {}
    }
    if a.len() < 2 {
        return;
    }
    intro(a, 2 * a.len().ilog2(), &mut cmp);
    for i in 1..a.len() {
        let mut j = i;
        while j > 0 && cmp(&a[j], &a[j - 1]).is_lt() {
            a.swap(j, j - 1);
            j -= 1;
        }
    }
}
fn heap_sort<T>(a: &mut [T], cmp: Compare<T>) {
    make_heap_by(a, &mut *cmp);
    for n in (2..=a.len()).rev() {
        pop_heap_by(&mut a[..n], &mut *cmp);
    }
}
fn intro<T>(mut a: &mut [T], mut depth: u32, cmp: Compare<T>) {
    while a.len() > 16 {
        if depth == 0 {
            return heap_sort(a, cmp);
        }
        depth -= 1;
        let i = partition(a, cmp);
        let (left, right) = a.split_at_mut(i);
        intro(right, depth, cmp);
        a = left;
    }
}
fn up<T>(a: &mut [T], mut i: usize, top: usize, cmp: Compare<T>) {
    while i > top {
        let p = (i - 1) / 2;
        if !cmp(&a[p], &a[i]).is_lt() {
            break;
        }
        a.swap(p, i);
        i = p;
    }
}
fn adjust<T>(a: &mut [T], top: usize, cmp: Compare<T>) {
    let mut i = top;
    while 2 * i + 1 < a.len() {
        let left = 2 * i + 1;
        // Right child wins ties, including when the displaced key is equal.
        let child = if left + 1 < a.len() && !cmp(&a[left + 1], &a[left]).is_lt() { left + 1 } else { left };
        a.swap(i, child);
        i = child;
    }
    up(a, i, top, cmp)
}
pub fn make_heap_by<T>(a: &mut [T], mut cmp: impl FnMut(&T, &T) -> Ordering) {
    if LIBRARY == Library::Llvm {
        return llvm::make_heap(a, &mut |x, y| cmp(x, y).is_lt());
    }
    for i in (0..a.len() / 2).rev() {
        adjust(a, i, &mut cmp)
    }
}
/// The last element is the newly appended key.
pub fn push_heap_by<T>(a: &mut [T], mut cmp: impl FnMut(&T, &T) -> Ordering) {
    if !a.is_empty() {
        up(a, a.len() - 1, 0, &mut cmp)
    }
}
/// Move the maximum to the last slot, keeping the prefix a heap.
pub fn pop_heap_by<T>(a: &mut [T], mut cmp: impl FnMut(&T, &T) -> Ordering) {
    if LIBRARY == Library::Llvm {
        return llvm::pop_heap(a, &mut |x, y| cmp(x, y).is_lt());
    }
    if a.len() > 1 {
        let last = a.len() - 1;
        a.swap(0, last);
        adjust(&mut a[..last], 0, &mut cmp)
    }
}

/// `std::partial_sort`: the `middle` smallest elements, sorted, come first.
pub fn partial_sort_by<T>(a: &mut [T], middle: usize, mut cmp: impl FnMut(&T, &T) -> Ordering) {
    // An empty front still gets the smallest element in libstdc++, but not in the other libraries.
    if middle == 0 && LIBRARY != Library::Gnu {
        return;
    }
    make_heap_by(&mut a[..middle], &mut cmp);
    for i in middle..a.len() {
        if cmp(&a[i], &a[0]).is_lt() {
            a.swap(0, i);
            if LIBRARY == Library::Llvm {
                llvm::sift_down(&mut a[..middle], 0, &mut |x, y| cmp(x, y).is_lt());
            } else {
                adjust(&mut a[..middle], 0, &mut cmp);
            }
        }
    }
    for n in (2..=middle).rev() {
        pop_heap_by(&mut a[..n], &mut cmp);
    }
}

fn partition<T>(a: &mut [T], cmp: Compare<T>) -> usize {
    let (x, y, z) = (1, a.len() / 2, a.len() - 1);
    let mut lt = |i: usize, j: usize| cmp(&a[i], &a[j]).is_lt();
    let median = if lt(x, y) {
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
    a.swap(0, median);
    let (mut i, mut j) = (1, a.len());
    loop {
        while cmp(&a[i], &a[0]).is_lt() {
            i += 1
        }
        j -= 1;
        while cmp(&a[0], &a[j]).is_lt() {
            j -= 1
        }
        if i >= j {
            break;
        }
        a.swap(i, j);
        i += 1;
    }
    i
}
/// `std::nth_element`, including the unsorted permutations on either side.
pub fn nth_element_by<T>(mut a: &mut [T], mut n: usize, mut cmp: impl FnMut(&T, &T) -> Ordering) {
    match LIBRARY {
        Library::Microsoft => return msvc::nth_element(a, n, &mut |x, y| cmp(x, y).is_lt()),
        Library::Llvm => return llvm::nth_element(a, n, &mut |x, y| cmp(x, y).is_lt()),
        Library::Gnu => {}
    }
    if n >= a.len() {
        return;
    }
    let mut depth = 2 * a.len().ilog2();
    while a.len() > 3 {
        if depth == 0 {
            make_heap_by(&mut a[..=n], &mut cmp);
            for i in n + 1..a.len() {
                if cmp(&a[i], &a[0]).is_lt() {
                    a.swap(0, i);
                    adjust(&mut a[..=n], 0, &mut cmp);
                }
            }
            a.swap(0, n);
            return;
        }
        depth -= 1;
        let cut = partition(a, &mut cmp);
        if cut <= n {
            a = &mut a[cut..];
            n -= cut;
        } else {
            a = &mut a[..cut];
        }
    }
    a.sort_by(cmp);
}
