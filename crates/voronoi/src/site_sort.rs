// libstdc++ introsort, or that of libc++ for macOS. Equivalent endpoint sites
// can have different source indices, so the permutation before unique is
// observable.
use orca_clipper2::cxx_sort::{LIBRARY, Library, llvm};

pub fn sort<T: Copy + Ord>(a: &mut [T]) {
    if LIBRARY == Library::Llvm {
        return llvm::sort(a, &mut |x, y| x < y);
    }
    if a.is_empty() {
        return;
    }
    partition(a, 2 * a.len().ilog2());
    for i in 1..a.len() {
        let mut j = i;
        while j > 0 && a[j] < a[j - 1] {
            a.swap(j, j - 1);
            j -= 1
        }
    }
}
fn partition<T: Copy + Ord>(a: &mut [T], depth: u32) {
    let n = a.len();
    if n <= 16 {
        return;
    }
    if depth == 0 {
        // libstdc++ partial_sort(first,last,last)
        for i in (0..n / 2).rev() {
            adjust(a, i)
        }
        for end in (1..n).rev() {
            a.swap(0, end);
            adjust(&mut a[..end], 0)
        }
        return;
    }
    let (x, y, z) = (1, n / 2, n - 1);
    let m = if a[x] < a[y] {
        if a[y] < a[z] {
            y
        } else if a[x] < a[z] {
            z
        } else {
            x
        }
    } else if a[x] < a[z] {
        x
    } else if a[y] < a[z] {
        z
    } else {
        y
    };
    a.swap(0, m);
    let (mut i, mut j) = (1, n - 1);
    loop {
        while a[i] < a[0] {
            i += 1
        }
        while a[0] < a[j] {
            j -= 1
        }
        if i >= j {
            break;
        }
        a.swap(i, j);
        i += 1;
        j -= 1;
    }
    partition(&mut a[i..], depth - 1);
    partition(&mut a[..i], depth - 1);
}
fn adjust<T: Copy + Ord>(a: &mut [T], start: usize) {
    let mut i = start;
    let v = a[i];
    while 2 * i + 1 < a.len() {
        let mut child = 2 * i + 1;
        if child + 1 < a.len() && a[child + 1] >= a[child] {
            child += 1
        }
        a[i] = a[child];
        i = child;
    }
    while i > start && a[(i - 1) / 2] < v {
        a[i] = a[(i - 1) / 2];
        i = (i - 1) / 2
    }
    a[i] = v;
}
