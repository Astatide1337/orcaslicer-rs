//! Laws that hold for any input, tested with random ones that proptest makes smaller when a test fails. The other tests
//! compare with the original on chosen or recorded inputs; these look for what nobody chose. A longer run:
//! `PROPTEST_CASES=100000 cargo test --release -p orca-properties`. With `ORCA_CORPUS=DIRECTORY` the damaged files are
//! made from the files there as well.
