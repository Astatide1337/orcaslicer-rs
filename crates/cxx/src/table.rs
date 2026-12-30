//! `std::unordered_map` and its relatives. The libraries keep all elements in one list, in which those of a bucket
//! are neighbors. A new one comes first, except for a new key of a multimap in libc++, which comes last. libstdc++ and
//! libc++ put a new bucket in front of the list and Microsoft's STL at its end. More buckets mean inserting everything
//! again in the order of the list, or in libc++ regrouping the list in place (`__hash_table`).
use crate::{LIBRARY, Library};
use std::collections::VecDeque;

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
        if self.len <= self.heads.len() {
            return;
        }
        let old: Vec<_> = self.nodes().collect();
        let size = match (LIBRARY, self.heads.len()) {
            (Library::Microsoft, 0) => 8,
            (Library::Microsoft, n) if n < 512 => n * 8,
            (Library::Microsoft, n) => n * 2,
            (Library::Llvm, 0) => 2,
            (Library::Llvm, n) => next_prime(2 * n + 1),
            (Library::Gnu, n) => PRIMES.into_iter().find(|&p| p > n).expect("the table exceeds the memory"),
        };
        self.heads = vec![NONE; size];
        self.used.clear();
        self.nodes.clear();
        if LIBRARY == Library::Llvm {
            return self.regroup(old);
        }
        // The multimap of libstdc++ keeps neighbors that stay in one bucket in their order, even if their keys differ.
        let keep = self.multi && LIBRARY == Library::Gnu;
        for run in old.chunk_by(|a, b| keep && a.1 % size == b.1 % size) {
            for &(item, hash) in run.iter().rev() {
                self.prepend(item, hash)
            }
        }
    }
    /// The rehash of libc++ walks the list. Buckets keep the order of their first elements. Elements stay while their
    /// bucket is the last one of the list, and others move to the front of theirs.
    fn regroup(&mut self, old: Vec<(T, usize)>) {
        let size = self.heads.len();
        let mut place = vec![NONE; size];
        let mut buckets: Vec<VecDeque<(T, usize)>> = vec![];
        let mut last = NONE;
        for node in old {
            let bucket = node.1 % size;
            if bucket == last {
                buckets[place[bucket]].push_back(node);
            } else if place[bucket] == NONE {
                place[bucket] = buckets.len();
                buckets.push(VecDeque::from([node]));
                last = bucket;
            } else {
                buckets[place[bucket]].push_front(node);
            }
        }
        for &(item, hash) in buckets.iter().rev().flat_map(|b| b.iter().rev()) {
            self.prepend(item, hash)
        }
    }
    fn push(&mut self, item: T, hash: usize) {
        let mut i = self.heads[hash % self.heads.len()];
        if i == NONE || !(self.multi && LIBRARY == Library::Llvm) {
            return self.prepend(item, hash);
        }
        while self.nodes[i].2 != NONE {
            i = self.nodes[i].2;
        }
        self.nodes[i].2 = self.nodes.len();
        self.nodes.push((item, hash, NONE));
    }
    fn prepend(&mut self, item: T, hash: usize) {
        let bucket = hash % self.heads.len();
        let head = std::mem::replace(&mut self.heads[bucket], self.nodes.len());
        if head == NONE {
            self.used.push(bucket)
        }
        self.nodes.push((item, hash, head));
    }
    fn nodes(&self) -> impl Iterator<Item = (T, usize)> + '_ {
        let n = self.used.len();
        (0..n).map(move |i| self.used[if LIBRARY == Library::Microsoft { i } else { n - 1 - i }]).flat_map(|bucket| {
            let node = |i: usize| self.nodes.get(i);
            std::iter::successors(node(self.heads[bucket]), move |n| node(n.2)).map(|n| (n.0, n.1))
        })
    }
    pub fn iter(&self) -> impl Iterator<Item = T> + '_ {
        self.nodes().map(|(item, _)| item)
    }
}

/// The smallest prime from the odd number `n`, as `__next_prime` of libc++ gives.
fn next_prime(n: usize) -> usize {
    (n..)
        .step_by(2)
        .find(|&p| (3..).step_by(2).take_while(|d| d * d <= p).all(|d| p % d != 0))
        .expect("the table exceeds the memory")
}

#[test]
fn every_element_is_visited_once_and_buckets_stay_together() {
    for n in [0, 1, 8, 9, 13, 14, 64, 65, 600, 5000] {
        let keys: Vec<usize> = (0..n).map(|i| i * 7919 % 100_003).collect();
        let mut order = crate::hash_order(keys.iter().copied(), |k| k);
        let size = if LIBRARY == Library::Gnu {
            PRIMES.into_iter().find(|&p| p >= n).unwrap()
        } else if LIBRARY == Library::Llvm {
            std::iter::successors(Some(2), |&p| Some(next_prime(2 * p + 1))).find(|&p| p >= n).unwrap()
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
