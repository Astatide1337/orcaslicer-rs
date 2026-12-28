//! libstdc++ stl_algo.h introsort. Equal-key order selects non-manifold
//! neighbours and the next edge at a vertex shared by several contours.
pub(super) fn sort<T: Copy, K: Ord>(a: &mut [T], key: impl Fn(&T) -> K + Copy) {
    if a.len() < 2 {
        return;
    }
    partition(a, 2 * a.len().ilog2(), key);
    for i in 1..a.len() {
        let mut j = i;
        while j > 0 && key(&a[j]) < key(&a[j - 1]) {
            a.swap(j, j - 1);
            j -= 1
        }
    }
}
fn partition<T: Copy, K: Ord>(a: &mut [T], depth: u32, key: impl Fn(&T) -> K + Copy) {
    if a.len() <= 16 {
        return;
    }
    if depth == 0 {
        for i in (0..a.len() / 2).rev() {
            adjust(a, i, key)
        }
        for end in (1..a.len()).rev() {
            a.swap(0, end);
            adjust(&mut a[..end], 0, key)
        }
        return;
    }
    let (x, y, z) = (1, a.len() / 2, a.len() - 1);
    let lt = |i: usize, j: usize| key(&a[i]) < key(&a[j]);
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
    let pivot = key(&a[0]);
    let (mut i, mut j) = (1, a.len());
    loop {
        while key(&a[i]) < pivot {
            i += 1
        }
        j -= 1;
        while pivot < key(&a[j]) {
            j -= 1
        }
        if i >= j {
            break;
        }
        a.swap(i, j);
        i += 1
    }
    partition(&mut a[i..], depth - 1, key);
    partition(&mut a[..i], depth - 1, key)
}
fn adjust<T: Copy, K: Ord>(a: &mut [T], top: usize, key: impl Fn(&T) -> K) {
    let v = a[top];
    let mut i = top;
    while 2 * i + 1 < a.len() {
        let l = 2 * i + 1;
        let child = if l + 1 < a.len() && key(&a[l + 1]) >= key(&a[l]) {
            l + 1
        } else {
            l
        };
        a[i] = a[child];
        i = child
    }
    while i > top && key(&a[(i - 1) / 2]) < key(&v) {
        a[i] = a[(i - 1) / 2];
        i = (i - 1) / 2
    }
    a[i] = v
}
