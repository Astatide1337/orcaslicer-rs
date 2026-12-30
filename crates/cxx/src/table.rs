//! `std::unordered_map` and its relatives. Both libraries keep all elements in one list, in which those of a bucket
//! are neighbors and a new one comes first. libstdc++ puts a new bucket in front of the list and Microsoft's STL at
//! its end. More buckets mean inserting everything again in the order of the list.
use crate::MSVC;

const PRIMES: [usize; 32] = [
    13,
    29,
    59,
    127,
    257,
    541,
    1109,
    2357,
    5087,
    10273,
    20753,
    42043,
    85229,
    172933,
    351061,
    712697,
    1447153,
    2938679,
    5967347,
    12117689,
    24607243,
    49969847,
    101473717,
    206062531,
    418451333,
    849749479,
    1725587117,
    3504151727,
    8589934583,
    25769803693,
    51539607551,
    103079215087,
];
const NONE: usize = usize::MAX;

/// A hash table without its lookup: only how its elements are ordered.
#[derive(Debug)]
pub struct HashOrder<T> {
    /// The last inserted node of each bucket.
    heads: Vec<usize>,
    /// The buckets in use, in the order in which they got their first element.
    used: Vec<usize>,
    /// Element, hash and the next node of the bucket.
    nodes: Vec<(T, usize, usize)>,
    len: usize,
    multi: bool,
}
impl<T> Default for HashOrder<T> {
    fn default() -> Self {
        Self { heads: vec![], used: vec![], nodes: vec![], len: 0, multi: false }
    }
}
impl<T: Copy> HashOrder<T> {
    /// Of a multimap or multiset.
    pub fn multi() -> Self {
        Self { multi: true, ..Default::default() }
    }
    /// Adds an element with a new key. A key that several elements of a multimap share is inserted once and counted
    /// with [`count`](Self::count) after that, which keeps the order of the keys.
    pub fn insert(&mut self, item: T, hash: usize) {
        self.count();
        self.push(item, hash);
    }
    /// Makes room for one more element, as every insertion does.
    pub fn count(&mut self) {
        self.len += 1;
        if self.len > self.heads.len() {
            let old: Vec<_> = self.nodes().collect();
            let size = match self.heads.len() {
                0 if MSVC => 8,
                n if MSVC && n < 512 => n * 8,
                n if MSVC => n * 2,
                n => PRIMES.into_iter().find(|&p| p > n).expect("the table exceeds the memory"),
            };
            self.heads = vec![NONE; size];
            self.used.clear();
            self.nodes.clear();
            // The multimap of libstdc++ keeps neighbors that stay in one bucket in their order, even if their keys differ.
            let keep = self.multi && !MSVC;
            for run in old.chunk_by(|a, b| keep && a.1 % size == b.1 % size) {
                for &(item, hash) in run.iter().rev() {
                    self.push(item, hash)
                }
            }
        }
    }
    fn push(&mut self, item: T, hash: usize) {
        let bucket = hash % self.heads.len();
        let head = std::mem::replace(&mut self.heads[bucket], self.nodes.len());
        if head == NONE {
            self.used.push(bucket)
        }
        self.nodes.push((item, hash, head));
    }
    fn nodes(&self) -> impl Iterator<Item = (T, usize)> + '_ {
        let n = self.used.len();
        (0..n).map(move |i| self.used[if MSVC { i } else { n - 1 - i }]).flat_map(|bucket| {
            let node = |i: usize| self.nodes.get(i);
            std::iter::successors(node(self.heads[bucket]), move |n| node(n.2)).map(|n| (n.0, n.1))
        })
    }
    pub fn iter(&self) -> impl Iterator<Item = T> + '_ {
        self.nodes().map(|(item, _)| item)
    }
}

#[test]
fn every_element_is_visited_once_and_buckets_stay_together() {
    for n in [0, 1, 8, 9, 13, 14, 64, 65, 600, 5000] {
        let keys: Vec<usize> = (0..n).map(|i| i * 7919 % 100_003).collect();
        let mut order = crate::hash_order(keys.iter().copied(), |k| k);
        let size = if !MSVC {
            PRIMES.into_iter().find(|&p| p >= n).unwrap()
        } else if n <= 512 {
            [8, 64, 512].into_iter().find(|&p| p >= n).unwrap()
        } else {
            n.next_power_of_two()
        };
        let runs = order.chunk_by(|a, b| a % size == b % size).count();
        let buckets: std::collections::HashSet<_> = keys.iter().map(|k| k % size).collect();
        assert_eq!(runs, buckets.len());
        order.sort_unstable();
        let mut keys = keys;
        keys.sort_unstable();
        assert_eq!(order, keys);
    }
}
