//! `std::sort` and `std::nth_element` of Microsoft's STL (`<algorithm>`, Apache-2.0 WITH LLVM-exception), for the
//! order of equal elements. Its heap functions leave the same order as those of libstdc++.
type Less<'a, T> = &'a mut dyn FnMut(&T, &T) -> bool;
const SMALL: usize = 32;

pub fn sort<T>(a: &mut [T], less: Less<T>) {
    let ideal = a.len();
    sort_unchecked(a, ideal, less)
}

fn sort_unchecked<T>(mut a: &mut [T], mut ideal: usize, less: Less<T>) {
    while a.len() > SMALL {
        if ideal == 0 {
            return super::heap_sort(a, &mut |x, y| {
                if less(x, y) { std::cmp::Ordering::Less } else { std::cmp::Ordering::Equal }
            });
        }
        let (start, end) = partition(a, less);
        ideal = (ideal >> 1) + (ideal >> 2);
        let (left, rest) = a.split_at_mut(start);
        let right = &mut rest[end - start..];
        let (short, long) = if left.len() < right.len() { (left, right) } else { (right, left) };
        sort_unchecked(short, ideal, less);
        a = long;
    }
    insertion(a, less)
}

pub fn nth_element<T>(mut a: &mut [T], mut n: usize, less: Less<T>) {
    if n >= a.len() {
        return;
    }
    let mut ideal = a.len();
    while a.len() > SMALL {
        if ideal < a.len() / 2 {
            return median_of_medians(a, n, less);
        }
        let (start, end) = partition(a, less);
        ideal = (ideal >> 1) + (ideal >> 2);
        if end <= n {
            a = &mut a[end..];
            n -= end;
        } else if start <= n {
            return;
        } else {
            a = &mut a[..start];
        }
    }
    insertion(a, less)
}

/// `_Nth_element_median_of_medians`, for input that the guessed pivots split badly.
fn median_of_medians<T>(mut a: &mut [T], mut n: usize, less: Less<T>) {
    while a.len() > SMALL {
        let medians = a.len() / 5;
        for i in 0..medians {
            let median = median5(a, 5 * i, less);
            a.swap(i, median);
        }
        let mid = medians / 2;
        median_of_medians(&mut a[..medians], mid, less);
        // Medians after the middle one are larger, so they go to the end and stay out of the partition.
        let last = a.len() - (medians - mid - 1);
        for (i, j) in (mid + 1..medians).zip(last..) {
            a.swap(i, j);
        }
        let center = a.len() / 2;
        a.swap(mid, center);
        let (start, end) = partition_by(&mut a[mid..last], center - mid, less);
        let (start, end) = (start + mid, end + mid);
        if end <= n {
            a = &mut a[end..];
            n -= end;
        } else if start <= n {
            return;
        } else {
            a = &mut a[..start];
        }
    }
    insertion(a, less)
}
/// Orders some of the five elements from `i` and returns where their median is.
fn median5<T>(a: &mut [T], i: usize, less: Less<T>) -> usize {
    let [first, second, third, fourth, fifth] = [i, i + 1, i + 2, i + 3, i + 4];
    med3(a, first, second, third, less);
    if less(&a[fifth], &a[fourth]) {
        a.swap(fourth, fifth);
    }
    if less(&a[fifth], &a[second]) {
        if less(&a[first], &a[fifth]) { fifth } else { first }
    } else if less(&a[second], &a[fourth]) {
        if less(&a[third], &a[fourth]) { third } else { fourth }
    } else {
        second
    }
}

fn insertion<T>(a: &mut [T], less: Less<T>) {
    for i in 1..a.len() {
        let mut j = i;
        if less(&a[i], &a[0]) {
            j = 0;
        } else {
            while less(&a[i], &a[j - 1]) {
                j -= 1;
            }
        }
        a[j..=i].rotate_right(1);
    }
}

fn med3<T>(a: &mut [T], x: usize, y: usize, z: usize, less: Less<T>) {
    if less(&a[y], &a[x]) {
        a.swap(y, x);
    }
    if less(&a[z], &a[y]) {
        a.swap(z, y);
        if less(&a[y], &a[x]) {
            a.swap(y, x);
        }
    }
}

/// Splits `a` into smaller, equal and larger elements and returns the range of the equal ones.
fn partition<T>(a: &mut [T], less: Less<T>) -> (usize, usize) {
    let (mid, last) = (a.len() / 2, a.len() - 1);
    if last > 40 {
        let step = (last + 1) >> 3;
        med3(a, 0, step, 2 * step, less);
        med3(a, mid - step, mid, mid + step, less);
        med3(a, last - 2 * step, last - step, last, less);
        med3(a, step, mid, last - step, less);
    } else {
        med3(a, 0, mid, last, less);
    }
    partition_by(a, mid, less)
}

/// The same around the element at `mid`.
fn partition_by<T>(a: &mut [T], mid: usize, less: Less<T>) -> (usize, usize) {
    // The pivots are a[start..end], a[low..start] are smaller and a[end..high] are larger.
    let (mut start, mut end) = (mid, mid + 1);
    while start > 0 && !less(&a[start - 1], &a[start]) && !less(&a[start], &a[start - 1]) {
        start -= 1;
    }
    while end < a.len() && !less(&a[end], &a[start]) && !less(&a[start], &a[end]) {
        end += 1;
    }
    let (mut high, mut low) = (end, start);
    loop {
        while high < a.len() {
            if !less(&a[start], &a[high]) {
                if less(&a[high], &a[start]) {
                    break;
                }
                a.swap(end, high);
                end += 1;
            }
            high += 1;
        }
        while low > 0 {
            if !less(&a[low - 1], &a[start]) {
                if less(&a[start], &a[low - 1]) {
                    break;
                }
                start -= 1;
                a.swap(start, low - 1);
            }
            low -= 1;
        }
        match (low == 0, high == a.len()) {
            (true, true) => return (start, end),
            (true, false) => {
                if end != high {
                    a.swap(start, end);
                }
                end += 1;
                a.swap(start, high);
                start += 1;
                high += 1;
            }
            (false, true) => {
                low -= 1;
                start -= 1;
                a.swap(low, start);
                end -= 1;
                a.swap(start, end);
            }
            (false, false) => {
                low -= 1;
                a.swap(high, low);
                high += 1;
            }
        }
    }
}
