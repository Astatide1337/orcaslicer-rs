//! `std::sort`, `std::nth_element` and the heap functions of LLVM's libc++ 19 (`__algorithm/sort.h`,
//! `nth_element.h`, `sift_down.h`, `push_heap.h` and `pop_heap.h`, Apache-2.0 WITH LLVM-exception), for the order of
//! equal elements.
//!
//! libc++ sorts plain numbers compared with `std::less` or `std::greater` by other steps (`__cond_swap` and
//! `__bitset_partition`). Equal numbers cannot be told apart (except both zeros), so the result is the same and they
//! are not ported.
//!
//! The bounds checks on the unguarded loops only matter for a comparison that is not a strict weak ordering.
type Less<'a, T> = &'a mut dyn FnMut(&T, &T) -> bool;
const INSERTION: usize = 24;
const NINTHER: usize = 128;

pub fn sort<T>(a: &mut [T], less: Less<T>) {
    if a.len() > 1 {
        intro(a, 0, a.len(), 2 * a.len().ilog2(), true, less);
    }
}

fn intro<T>(a: &mut [T], mut first: usize, mut last: usize, mut depth: u32, mut leftmost: bool, less: Less<T>) {
    loop {
        let len = last - first;
        match len {
            0 | 1 => return,
            2 => {
                if less(&a[last - 1], &a[first]) {
                    a.swap(first, last - 1);
                }
                return;
            }
            3..=5 => return small(a, first, len, less),
            _ => {}
        }
        if len < INSERTION {
            return insertion(a, first, last, if leftmost { first } else { 0 }, less);
        }
        if depth == 0 {
            make_heap(&mut a[first..last], less);
            return sort_heap(&mut a[first..last], less);
        }
        depth -= 1;
        let half = first + len / 2;
        if len > NINTHER {
            sort3(a, first, half, last - 1, less);
            sort3(a, first + 1, half - 1, last - 2, less);
            sort3(a, first + 2, half + 1, last - 3, less);
            sort3(a, half - 1, half, half + 1, less);
            a.swap(first, half);
        } else {
            sort3(a, half, first, last - 1, less);
        }
        // A pivot that equals the element before the range: everything equal to it belongs to the left.
        if !leftmost && !less(&a[first - 1], &a[first]) {
            first = partition_equals_left(a, first, last, less);
            continue;
        }
        let (pivot, partitioned) = partition(a, first, last, less);
        if partitioned {
            let left = incomplete_insertion(a, first, pivot, less);
            if incomplete_insertion(a, pivot + 1, last, less) {
                if left {
                    return;
                }
                last = pivot;
                continue;
            } else if left {
                first = pivot + 1;
                continue;
            }
        }
        intro(a, first, pivot, depth, leftmost, less);
        leftmost = false;
        first = pivot + 1;
    }
}

/// Orders three elements and returns the number of swaps.
fn sort3<T>(a: &mut [T], x: usize, y: usize, z: usize, less: Less<T>) -> u32 {
    if !less(&a[y], &a[x]) {
        if !less(&a[z], &a[y]) {
            return 0;
        }
        a.swap(y, z);
        if less(&a[y], &a[x]) {
            a.swap(x, y);
            return 2;
        }
        return 1;
    }
    if less(&a[z], &a[y]) {
        a.swap(x, z);
        return 1;
    }
    a.swap(x, y);
    if less(&a[z], &a[y]) {
        a.swap(y, z);
        return 2;
    }
    1
}

/// `__sort3`, `__sort4` and `__sort5` on the `len` elements from `x`.
fn small<T>(a: &mut [T], x: usize, len: usize, less: Less<T>) {
    sort3(a, x, x + 1, x + 2, less);
    for end in x + 3..x + len {
        let mut i = end;
        while i > x && less(&a[i], &a[i - 1]) {
            a.swap(i, i - 1);
            i -= 1;
        }
    }
}

/// Sorts `a[first..last]` by insertion, looking down as far as `bound`.
fn insertion<T>(a: &mut [T], first: usize, last: usize, bound: usize, less: Less<T>) {
    for i in first + 1..last {
        insert(a, i, bound, less);
    }
}

fn insert<T>(a: &mut [T], i: usize, bound: usize, less: Less<T>) -> bool {
    let mut j = i;
    while j > bound && less(&a[i], &a[j - 1]) {
        j -= 1;
    }
    a[j..=i].rotate_right(1);
    j < i
}

/// Sorts a range that is nearly in order, or gives up after moving eight elements.
fn incomplete_insertion<T>(a: &mut [T], first: usize, last: usize, less: Less<T>) -> bool {
    let len = last - first;
    match len {
        0 | 1 => return true,
        2 => {
            if less(&a[last - 1], &a[first]) {
                a.swap(first, last - 1);
            }
            return true;
        }
        3..=5 => {
            small(a, first, len, less);
            return true;
        }
        _ => {}
    }
    sort3(a, first, first + 1, first + 2, less);
    let mut moved = 0;
    for i in first + 3..last {
        if insert(a, i, first, less) {
            moved += 1;
            if moved == 8 {
                return i + 1 == last;
            }
        }
    }
    true
}

/// Puts elements equal to the pivot `a[first]` to its right. Returns the place of the pivot and whether nothing had to
/// move.
fn partition<T>(a: &mut [T], first: usize, last: usize, less: Less<T>) -> (usize, bool) {
    let (mut i, mut j) = (first + 1, last);
    while i + 1 < a.len() && less(&a[i], &a[first]) {
        i += 1;
    }
    if first == i - 1 {
        while i < j {
            j -= 1;
            if less(&a[j], &a[first]) {
                break;
            }
        }
    } else {
        j -= 1;
        while j > 0 && !less(&a[j], &a[first]) {
            j -= 1;
        }
    }
    let partitioned = i >= j;
    while i < j {
        a.swap(i, j);
        i += 1;
        while i + 1 < a.len() && less(&a[i], &a[first]) {
            i += 1;
        }
        j -= 1;
        while j > 0 && !less(&a[j], &a[first]) {
            j -= 1;
        }
    }
    a.swap(first, i - 1);
    (i - 1, partitioned)
}

/// Puts elements equal to the pivot `a[first]` to its left and returns the start of the others.
fn partition_equals_left<T>(a: &mut [T], first: usize, last: usize, less: Less<T>) -> usize {
    let (mut i, mut j) = (first + 1, last);
    if less(&a[first], &a[last - 1]) {
        while i + 1 < a.len() && !less(&a[first], &a[i]) {
            i += 1;
        }
    } else {
        while i < last && !less(&a[first], &a[i]) {
            i += 1;
        }
    }
    if i < j {
        j -= 1;
        while j > 0 && less(&a[first], &a[j]) {
            j -= 1;
        }
    }
    while i < j {
        a.swap(i, j);
        i += 1;
        while i + 1 < a.len() && !less(&a[first], &a[i]) {
            i += 1;
        }
        j -= 1;
        while j > 0 && less(&a[first], &a[j]) {
            j -= 1;
        }
    }
    a.swap(first, i - 1);
    i
}

pub fn nth_element<T>(a: &mut [T], nth: usize, less: Less<T>) {
    let (mut first, mut last) = (0, a.len());
    loop {
        if nth >= last {
            return;
        }
        let len = last - first;
        match len {
            0 | 1 => return,
            2 => {
                if less(&a[last - 1], &a[first]) {
                    a.swap(first, last - 1);
                }
                return;
            }
            3 => {
                sort3(a, first, first + 1, last - 1, less);
                return;
            }
            4..=7 => return selection(&mut a[first..last], less),
            _ => {}
        }
        let mut m = first + len / 2;
        let mut swaps = sort3(a, first, m, last - 1, less);
        let (mut i, mut j) = (first, last - 1);
        if !less(&a[i], &a[m]) {
            // The first element equals the pivot. Look for a smaller one to guard the downward search.
            let guard = loop {
                j -= 1;
                if i == j {
                    break false;
                }
                if less(&a[j], &a[m]) {
                    break true;
                }
            };
            if guard {
                a.swap(i, j);
                swaps += 1;
            } else {
                // Nothing is smaller: split into the elements equal to the first and the larger ones.
                i += 1;
                j = last - 1;
                if !less(&a[first], &a[j]) {
                    loop {
                        if i == j {
                            return;
                        }
                        if less(&a[first], &a[i]) {
                            a.swap(i, j);
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                }
                if i == j {
                    return;
                }
                loop {
                    while i + 1 < a.len() && !less(&a[first], &a[i]) {
                        i += 1;
                    }
                    j -= 1;
                    while j > 0 && less(&a[first], &a[j]) {
                        j -= 1;
                    }
                    if i >= j {
                        break;
                    }
                    a.swap(i, j);
                    i += 1;
                }
                if nth < i {
                    return;
                }
                first = i;
                continue;
            }
        }
        i += 1;
        if i < j {
            loop {
                while i + 1 < a.len() && less(&a[i], &a[m]) {
                    i += 1;
                }
                j -= 1;
                while j > 0 && !less(&a[j], &a[m]) {
                    j -= 1;
                }
                if i >= j {
                    break;
                }
                a.swap(i, j);
                swaps += 1;
                if m == i {
                    m = j;
                }
                i += 1;
            }
        }
        if i != m && less(&a[m], &a[i]) {
            a.swap(i, m);
            swaps += 1;
        }
        if nth == i {
            return;
        }
        if swaps == 0 {
            // Nothing moved: stop if the side of `nth` is in order.
            let side = if nth < i { first..i } else { i..last };
            if (side.start + 1..side.end).all(|k| !less(&a[k], &a[k - 1])) {
                return;
            }
        }
        if nth < i {
            last = i;
        } else {
            first = i + 1;
        }
    }
}

fn selection<T>(a: &mut [T], less: Less<T>) {
    for i in 0..a.len() - 1 {
        let mut min = i;
        for k in i + 1..a.len() {
            if less(&a[k], &a[min]) {
                min = k;
            }
        }
        a.swap(i, min);
    }
}

/// The larger child of `i` in a heap of `len` elements, the left one if both are equal.
fn child<T>(a: &[T], i: usize, len: usize, less: Less<T>) -> usize {
    let left = 2 * i + 1;
    if left + 1 < len && less(&a[left], &a[left + 1]) { left + 1 } else { left }
}

pub fn sift_down<T>(a: &mut [T], mut i: usize, less: Less<T>) {
    let len = a.len();
    if len < 2 || (len - 2) / 2 < i {
        return;
    }
    let mut c = child(a, i, len, less);
    if less(&a[c], &a[i]) {
        return;
    }
    loop {
        // The displaced element moves down with each swap.
        a.swap(i, c);
        i = c;
        if (len - 2) / 2 < i {
            return;
        }
        c = child(a, i, len, less);
        if less(&a[c], &a[i]) {
            return;
        }
    }
}

pub fn make_heap<T>(a: &mut [T], less: Less<T>) {
    for i in (0..a.len() / 2).rev() {
        sift_down(a, i, less);
    }
}

/// Goes down to a leaf along the larger children, puts the last element there and lets it rise. (`push_heap` is the
/// same as in libstdc++.)
pub fn pop_heap<T>(a: &mut [T], less: Less<T>) {
    let len = a.len();
    if len < 2 {
        return;
    }
    let mut hole = 0;
    while hole <= (len - 2) / 2 {
        let c = child(a, hole, len, less);
        a.swap(hole, c);
        hole = c;
    }
    if hole != len - 1 {
        a.swap(hole, len - 1);
        while hole > 0 && less(&a[(hole - 1) / 2], &a[hole]) {
            a.swap((hole - 1) / 2, hole);
            hole = (hole - 1) / 2;
        }
    }
}

pub fn sort_heap<T>(a: &mut [T], less: Less<T>) {
    for n in (2..=a.len()).rev() {
        pop_heap(&mut a[..n], less);
    }
}
