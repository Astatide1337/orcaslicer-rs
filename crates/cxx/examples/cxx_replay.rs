//! Prints what `oracle/cxx/cxx.cpp` prints. Built for one C++ library, both have to agree byte by byte.
use orca_clipper2::cxx_sort;
use orca_cxx::{
    HashOrder, equal_range, hash, hash_order,
    random::{Engine, Mt19937, Mt19937_64, sample, shuffle},
};

fn show(name: &str, items: impl IntoIterator<Item = impl std::fmt::Display>) {
    print!("{name}");
    items.into_iter().for_each(|x| print!(" {x}"));
    println!();
}
fn run() {
    let mut rng = Mt19937_64::new(7);
    for n in (0..80).chain([500, 513, 600, 1025, 5000, 40_000]) {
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
        show("multi", order.iter().flat_map(|k| equal_range(&cells[&k]).copied().collect::<Vec<_>>()));
    }
    for text in ["", "a", "zig-zag", "adaptivecubic", "a longer text of several blocks"] {
        show("string", [hash::bytes(text.as_bytes())]);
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
