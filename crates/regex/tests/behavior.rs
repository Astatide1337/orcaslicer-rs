use orca_regex::Regex;

#[test]
fn byte_offsets_and_empty_retries() {
    let dot = Regex::new(b".").unwrap();
    assert!(!dot.is_match("é".as_bytes()).unwrap());
    assert_eq!(dot.replace_all("é".as_bytes(), b"<$&>").unwrap(), b"<\xc3><\xa9>");
    let lazy = Regex::new(b"a*?").unwrap();
    assert_eq!(lazy.replace_all(b"a", b"<$&>").unwrap(), b"<><a><>");
    let line = Regex::new(b"^b").unwrap();
    assert_eq!(line.search(b"a\r\nb").unwrap().unwrap().get(0), Some(&(3..4)));
}
#[test]
fn last_closed_group() {
    let r = Regex::new(b"(a(b))").unwrap();
    assert_eq!(r.replace_all(b"ab", b"$^N:$+").unwrap(), b"ab:b");
}
#[test]
fn nesting_limit() {
    let p = [vec![b'('; 400], vec![b')'; 400]].concat();
    let e = Regex::new(&p).unwrap_err();
    assert_eq!((e.code, e.position), (18, 400));
}
#[test]
fn case_insensitive_urls() {
    let r = Regex::compile(br"^(bambustudioopen):\/\/", true).unwrap();
    assert!(r.search(b"BambuStudioOpen://model").unwrap().is_some());
}
