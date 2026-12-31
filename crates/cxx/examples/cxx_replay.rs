//! Prints what `oracle/cxx/cxx.cpp` prints. Built for one C++ library, both have to agree byte by byte.
use std::cmp::Ordering;

use orca_clipper2::cxx_sort;
use orca_cxx::{
    HashOrder, LIBRARY, Library, equal_range, hash, hash_order,
    random::{Engine, Mt19937, Mt19937_64, sample, shuffle},
};

fn show(name: &str, items: impl IntoIterator<Item = impl std::fmt::Display>) {
    print!("{name}");
    items.into_iter().for_each(|x| print!(" {x}"));
    println!();
}
type Item = (i64, usize);
fn show_ids(name: &str, items: &[Item]) {
    show(name, items.iter().map(|i| i.1));
}
fn by(a: &Item, b: &Item) -> Ordering {
    a.0.cmp(&b.0)
}

/// McIlroy's adversary makes up the values while the sort runs, until it falls back to a heap sort.
fn adversary(n: usize, select: bool) {
    let mut value = vec![n; n];
    let mut ids: Vec<usize> = (0..n).collect();
    let (mut solid, mut candidate) = (0, 0);
    let cmp = |&x: &usize, &y: &usize| {
        let less = {
            if value[x] == n && value[y] == n {
                value[if x == candidate { x } else { y }] = solid;
                solid += 1;
            }
            if value[x] == n {
                candidate = x;
            } else if value[y] == n {
                candidate = y;
            }
            value[x] < value[y]
        };
        // The sorts only ask whether one is less.
        if less { Ordering::Less } else { Ordering::Greater }
    };
    if select {
        cxx_sort::nth_element_by(&mut ids, n / 2, cmp)
    } else {
        cxx_sort::sort_by(&mut ids, cmp)
    }
    show("adversary", &value);
    // The same values with ties.
    let mut items: Vec<Item> = (0..n).map(|i| ((value[i] / 3) as i64, i)).collect();
    if select {
        cxx_sort::nth_element_by(&mut items, n / 2, by)
    } else {
        cxx_sort::sort_by(&mut items, by)
    }
    show_ids("killed", &items);
}

fn sorting() {
    let mut rng = Mt19937_64::new(11);
    for n in (0..=40).chain([63, 64, 65, 127, 128, 129, 130, 200, 255, 256, 257, 300, 513, 1000, 5000]) {
        for pattern in 0..8 {
            let items: Vec<Item> = (0..n)
                .map(|i| {
                    let r = (rng.draw() % (n as u64 + 1)) as i64;
                    let (i64n, k) = (n as i64, i as i64);
                    let late = if i % 20 == 7 { r } else { k };
                    let key = [r, r / 8, r % 3, 0, k / 3, (i64n - k) / 3, k.min(i64n - k) / 2, late];
                    (key[pattern], i)
                })
                .collect();
            let mut a = items.clone();
            cxx_sort::sort_by(&mut a, by);
            show_ids("sort", &a);
            for k in [Some(0), Some(n / 10), Some(n / 2), n.checked_sub(1)].into_iter().flatten() {
                if k < n {
                    a.clone_from(&items);
                    cxx_sort::nth_element_by(&mut a, k, by);
                    show_ids("nth", &a);
                }
            }
            for k in [n.min(3), n / 3] {
                a.clone_from(&items);
                cxx_sort::partial_sort_by(&mut a, k, by);
                show_ids("partial", &a);
            }
            a.clear();
            let mut popped = vec![];
            for (i, &item) in items.iter().enumerate() {
                a.push(item);
                cxx_sort::push_heap_by(&mut a, by);
                if i % 3 == 2 {
                    cxx_sort::pop_heap_by(&mut a, by);
                    popped.extend(a.pop().map(|p| p.1));
                }
            }
            show("popped", popped);
            show_ids("heap", &a);
            a.clone_from(&items);
            cxx_sort::make_heap_by(&mut a, by);
            show_ids("made", &a);
            for end in (2..=a.len()).rev() {
                cxx_sort::pop_heap_by(&mut a[..end], by);
            }
            show_ids("sorted", &a);
            // The comparison of lightning/distance.rs, which is not transitive.
            for r in [0, 2, 20] {
                let mut cells: Vec<(i64, i64, usize)> =
                    items.iter().map(|&(d, i)| (d, (d * 7 + i as i64 * 13) % 101, i)).collect();
                cxx_sort::stable_sort_by(&mut cells, |a, b| if (b.0 - a.0).abs() > r { a.0 < b.0 } else { a.1 < b.1 });
                show("stable", cells.iter().map(|c| c.2));
            }
            // Plain numbers, which libc++ sorts by other steps.
            let mut plain: Vec<i64> = items.iter().map(|i| i.0).collect();
            let mut real: Vec<f64> = plain.iter().map(|&x| x as f64 / 7.).collect();
            cxx_sort::sort_by(&mut plain, Ord::cmp);
            show("plain", &plain);
            cxx_sort::sort_by(&mut plain, |a, b| b.cmp(a));
            show("greater", &plain);
            cxx_sort::sort_by(&mut real, f64::total_cmp);
            show("reals", real.iter().map(|x| x.to_bits()));
        }
    }
    for n in [100, 1000, 5000] {
        adversary(n, false);
        // Microsoft's falls back to medians of medians, which is not ported.
        if LIBRARY != Library::Microsoft {
            adversary(n, true);
        }
    }
}

/// The positions of the keys in the order of a multimap.
fn multimap(keys: &[i64]) -> Vec<usize> {
    let mut cells = std::collections::HashMap::<i64, Vec<usize>>::new();
    let mut order = HashOrder::multi();
    for (i, &k) in keys.iter().enumerate() {
        let cell = cells.entry(k).or_default();
        if cell.is_empty() {
            order.insert(k, k as usize)
        } else {
            order.count()
        }
        cell.push(i);
    }
    order.iter().flat_map(|k| equal_range(&cells[&k]).copied().collect::<Vec<_>>()).collect()
}

fn run() {
    let mut rng = Mt19937_64::new(7);
    for n in (0..80).chain([127, 128, 129, 500, 513, 600, 1025, 5000, 40_000]) {
        let mut seen = std::collections::HashSet::new();
        // Many keys share a bucket, and some are equal.
        let keys: Vec<i64> =
            (0..n).map(|_| (rng.draw() % (3 * n + 1)) as i64 * [1, 8, 13, 64][n as usize % 4]).collect();
        let unique = || keys.iter().copied().filter(|k| seen.insert(*k)).collect::<Vec<_>>();
        let distinct = { unique }();
        show("raw", hash_order(distinct.iter().copied(), |k| k as usize));
        show("std", hash_order(distinct.iter().copied(), |k| hash::long(k) as usize));
        // Positions sorted by keys with ties, and after a selection of the median.
        let mut ids: Vec<usize> = (0..keys.len()).collect();
        let by = |a: &usize, b: &usize| (keys[*a] % 50).cmp(&(keys[*b] % 50));
        cxx_sort::sort_by(&mut ids, by);
        show("sort", &ids);
        let mut ids: Vec<usize> = (0..keys.len()).collect();
        if n > 0 {
            cxx_sort::nth_element_by(&mut ids, keys.len() / 2, by);
        }
        show("nth", &ids);
        show("multi", multimap(&keys));
        // Few keys with many elements each.
        let step = [1, 8, 13, 64][n as usize % 4];
        let crowd: Vec<i64> = keys.iter().map(|k| k % (n as i64 / 4 + 1) * step).collect();
        show("crowd", multimap(&crowd));
    }
    sorting();
    for text in ["", "a", "zig-zag", "adaptivecubic", "a longer text of several blocks"] {
        show("string", [hash::bytes(text.as_bytes())]);
    }
    for len in 0..300 {
        let text: Vec<u8> = (0..len).map(|i| ((i * 37 + len) % 251) as u8).collect();
        show("bytes", [hash::bytes(&text)]);
    }
    for x in [0., -0., 1., -1.5, 0.1, 1e300] {
        show("double", [hash::double(x)]);
    }
    for x in [0, 1, -1, 12345, i32::MIN] {
        show("int", [hash::int(x)]);
    }
    show("bool", [hash::byte(0), hash::byte(1)]);
    for n in (1..40).chain([100, 1000, 70_000]) {
        let mut small = Mt19937::new(n as u32);
        let mut large = Mt19937_64::new(n as u64);
        for _ in 0..3 {
            let mut items: Vec<_> = (0..n).collect();
            shuffle(&mut items, &mut small);
            shuffle(&mut items, &mut large);
            show("shuffle", items);
            show("sample", sample(n, 3, &mut small));
        }
        show("integer", (0..20).map(|_| small.integer(-3, n as i32)));
        let mut extreme: Vec<i32> = (0..4).map(|_| small.integer(i32::MIN, i32::MAX)).collect();
        extreme.extend((0..4).map(|_| small.integer(n as i32, n as i32)));
        extreme.extend((0..20).map(|_| small.integer(0, 1_500_000_000)));
        show("extreme", extreme);
        show("below", (0..20).map(|_| large.below(n)));
        show("real", (0..20).map(|_| small.real(0., 1.).to_bits()));
        show("wide", (0..20).map(|_| large.canonical().to_bits()));
    }
}
fn main() {
    run()
}
#[test]
fn replay() {
    run()
}
