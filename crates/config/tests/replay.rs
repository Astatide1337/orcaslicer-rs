//! Replays requests that the reference answered. Regenerate the answers with
//! `oracle/config/run.sh generate`.

#[path = "../examples/replay.rs"]
mod replay;

#[test]
fn answers_match_the_reference() {
    let recorded = include_str!("replay.txt");
    let mut count = 0;
    let mut starts: Vec<usize> = recorded.match_indices("\nrequest ").map(|(i, _)| i + 1).collect();
    starts.insert(0, 0);
    starts.push(recorded.len());
    for range in starts.windows(2) {
        let expected = &recorded[range[0]..range[1]];
        let request = expected.lines().next().unwrap().strip_prefix("request ").unwrap();
        assert_eq!(replay::replay(request).unwrap(), expected);
        count += 1;
    }
    assert!(count > 5000, "{count} answers recorded");
}
