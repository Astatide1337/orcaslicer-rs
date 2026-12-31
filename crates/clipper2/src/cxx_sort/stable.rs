//! `std::stable_sort` of the three libraries. Their comparisons differ in which pairs they look at, which shows with a
//! comparison that is not transitive (`lightning/distance.rs`). The buffer is assumed to be available.
use super::{LIBRARY, Library};

pub fn stable_sort_by<T: Copy>(a: &mut [T], less: impl Fn(&T, &T) -> bool + Copy) {
    let mut tmp = Vec::with_capacity(a.len());
    match LIBRARY {
        Library::Llvm => llvm(a, 128, less, &mut tmp),
        Library::Microsoft if a.len() <= 32 => insertion(a, less),
        _ => halves(a, less, &mut tmp),
    }
}

/// Insertion that looks at the first element before the others, as in libstdc++ and Microsoft's STL.
fn insertion<T: Copy>(a: &mut [T], less: impl Fn(&T, &T) -> bool) {
    for i in 1..a.len() {
        let v = a[i];
        let mut j = i;
        if less(&v, &a[0]) {
            j = 0;
        } else {
            while j > 0 && less(&v, &a[j - 1]) {
                j -= 1;
            }
        }
        a[j..=i].rotate_right(1);
    }
}

fn merge<T: Copy>(a: &mut [T], mid: usize, less: impl Fn(&T, &T) -> bool, back: bool, tmp: &mut Vec<T>) {
    tmp.clear();
    let (x, y) = a.split_at(mid);
    if back {
        let (mut i, mut j) = (x.len(), y.len());
        while i > 0 && j > 0 {
            if less(&y[j - 1], &x[i - 1]) {
                i -= 1;
                tmp.push(x[i]);
            } else {
                j -= 1;
                tmp.push(y[j]);
            }
        }
        tmp.extend(x[..i].iter().rev());
        tmp.extend(y[..j].iter().rev());
        tmp.reverse();
    } else {
        let (mut i, mut j) = (0, 0);
        while i < x.len() && j < y.len() {
            if less(&y[j], &x[i]) {
                tmp.push(y[j]);
                j += 1;
            } else {
                tmp.push(x[i]);
                i += 1;
            }
        }
        tmp.extend_from_slice(&x[i..]);
        tmp.extend_from_slice(&y[j..]);
    }
    a.copy_from_slice(tmp);
}

/// libc++ splits from the top. It inserts runs of up to 128 elements, or of up to 8 in a half that it sorts into its
/// buffer, and each level changes between the two.
fn llvm<T: Copy>(a: &mut [T], leaf: usize, less: impl Fn(&T, &T) -> bool + Copy, tmp: &mut Vec<T>) {
    if a.len() <= leaf {
        for i in 1..a.len() {
            let v = a[i];
            let mut j = i;
            while j > 0 && less(&v, &a[j - 1]) {
                j -= 1;
            }
            a[j..=i].rotate_right(1);
        }
        return;
    }
    let mid = a.len() / 2;
    let next = if leaf == 8 { 128 } else { 8 };
    llvm(&mut a[..mid], next, less, tmp);
    llvm(&mut a[mid..], next, less, tmp);
    merge(a, mid, less, false, tmp);
}

/// libstdc++ and Microsoft's STL merge the runs of each half from the bottom.
fn halves<T: Copy>(a: &mut [T], less: impl Fn(&T, &T) -> bool + Copy, tmp: &mut Vec<T>) {
    let run = if LIBRARY == Library::Microsoft { 32 } else { 7 };
    let mid = a.len().div_ceil(2);
    let odd = a.len() % 2 == 1;
    let (x, y) = a.split_at_mut(mid);
    for part in [x, y] {
        for chunk in part.chunks_mut(run) {
            insertion(chunk, less);
        }
        let mut step = run;
        while step < part.len() {
            for block in part.chunks_mut(2 * step) {
                if block.len() > step {
                    merge(block, step, less, false, tmp);
                }
            }
            step *= 2;
        }
    }
    if LIBRARY == Library::Microsoft {
        finish(a, mid, less);
    } else {
        merge(a, mid, less, odd, tmp);
    }
}

/// The last merge of Microsoft's `stable_sort`. It skips what is in place already and then knows the lowest and the
/// highest element, so it compares other pairs than a plain merge.
fn finish<T: Copy>(v: &mut [T], mid: usize, less: impl Fn(&T, &T) -> bool) {
    let Some(first) = (0..mid).find(|&i| less(&v[mid], &v[i])) else { return };
    let highest = v[mid - 1];
    let last = (mid + 1..v.len()).rev().find(|&i| less(&v[i], &highest)).unwrap_or(mid) + 1;
    let (left, right) = (v[first..mid].to_vec(), v[mid..last].to_vec());
    let (n, m) = (left.len(), right.len());
    let mut out = Vec::with_capacity(n + m);
    if n == 1 || m == 1 {
        out.extend_from_slice(&right);
        out.extend_from_slice(&left);
    } else if n <= m {
        let (mut i, mut j) = (0, 1);
        out.push(right[0]);
        while i < n - 1 && j < m {
            if less(&right[j], &left[i]) {
                out.push(right[j]);
                j += 1
            } else {
                out.push(left[i]);
                i += 1
            }
        }
        // The highest element goes last.
        out.extend_from_slice(&right[j..]);
        out.extend_from_slice(&left[i..]);
    } else {
        let (mut i, mut j) = (n - 1, m);
        out.push(left[n - 1]);
        while i > 0 && j > 1 {
            if less(&right[j - 1], &left[i - 1]) {
                i -= 1;
                out.push(left[i])
            } else {
                j -= 1;
                out.push(right[j])
            }
        }
        // The lowest element goes first.
        out.extend(left[..i].iter().rev());
        out.extend(right[..j].iter().rev());
        out.reverse()
    }
    v[first..last].copy_from_slice(&out);
}
