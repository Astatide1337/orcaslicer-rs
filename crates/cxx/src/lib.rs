//! What the C++ standard leaves to the library, and what reaches the output of OrcaSlicer: the order in which hash
//! tables are traversed, `std::hash`, and how `std::shuffle` and `std::sample` use a random generator. The official
//! release for Windows is built with Microsoft's STL, the one for macOS with LLVM's libc++ (19, in Xcode 16.4; headers
//! under Apache-2.0 WITH LLVM-exception) and the one for Linux with libstdc++. (Their sorting is
//! `orca_clipper2::cxx_sort`.)
//!
//! `RUSTFLAGS='--cfg orca_cxx="msvc"'` chooses the behavior of Windows on any system, `"libcxx"` that of macOS and
//! `"libstdcxx"` that of Linux.
pub mod hash;
pub mod random;
pub mod table;

pub use orca_clipper2::cxx_sort::{LIBRARY, Library};
pub use table::HashOrder;

/// The order in which a hash table is traversed after inserting `items`, whose keys have to differ.
pub fn hash_order<T: Copy>(items: impl IntoIterator<Item = T>, hash: impl Fn(T) -> usize) -> Vec<T> {
    let mut table = HashOrder::default();
    for item in items {
        table.insert(item, hash(item));
    }
    table.iter().collect()
}

/// The elements of one key of a multimap, given in the order of their insertion, as `equal_range` visits them.
pub fn equal_range<T>(items: &[T]) -> impl Iterator<Item = &T> + '_ {
    let n = items.len();
    (0..n).map(move |i| &items[if LIBRARY == Library::Gnu { n - 1 - i } else { i }])
}
