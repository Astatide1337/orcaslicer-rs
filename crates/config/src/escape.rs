//! C-style escaping used in configuration values (`Config.cpp`).

fn push_escaped(out: &mut String, c: char) {
    match c {
        '\r' => out.push_str("\\r"),
        '\n' => out.push_str("\\n"),
        '\\' | '"' => {
            out.push('\\');
            out.push(c);
        }
        _ => out.push(c),
    }
}

/// `escape_string_cstyle`: escapes quotes, CR, LF and backslash.
pub fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    s.chars().for_each(|c| push_escaped(&mut out, c));
    out
}

/// `escape_strings_cstyle`: joins with `;`, quoting items that need it.
pub fn escape_strings<S: AsRef<str>>(items: &[S]) -> String {
    let mut out = String::new();
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        let s = item.as_ref();
        let quote = (items.len() == 1 && s.is_empty()) || s.contains([' ', '\t', ';', '\\', '"', '\r', '\n']);
        if quote {
            out.push('"');
            s.chars().for_each(|c| push_escaped(&mut out, c));
            out.push('"');
        } else {
            out.push_str(s);
        }
    }
    out
}

fn unescape_char(c: char) -> char {
    match c {
        'r' => '\r',
        'n' => '\n',
        c => c,
    }
}

/// `unescape_string_cstyle`; `None` when the text ends in a lone backslash.
pub fn unescape_string(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        out.push(if c == '\\' { unescape_char(it.next()?) } else { c });
    }
    Some(out)
}

/// `unescape_strings_cstyle`: appends the items to `out`. Items parsed before
/// a syntax error stay in `out`, as upstream leaves them.
pub fn unescape_strings(s: &str, out: &mut Vec<String>) -> bool {
    let mut it = s.chars().peekable();
    if it.peek().is_none() {
        return true;
    }
    // Returns false when the text ends inside the run of blanks.
    fn skip_blanks(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> bool {
        while let Some(' ' | '\t') = it.peek() {
            it.next();
            if it.peek().is_none() {
                return false;
            }
        }
        true
    }
    loop {
        if !skip_blanks(&mut it) {
            return true;
        }
        let mut word = String::new();
        if it.peek() == Some(&'"') {
            it.next();
            loop {
                match it.next() {
                    None => return false,
                    Some('"') => break,
                    Some('\\') => match it.next() {
                        None => return false,
                        Some(c) => word.push(unescape_char(c)),
                    },
                    Some(c) => word.push(c),
                }
            }
        } else {
            while let Some(c) = it.next_if(|c| *c != ';') {
                word.push(c);
            }
        }
        out.push(word);
        if it.peek().is_none() || !skip_blanks(&mut it) {
            return true;
        }
        if it.next() != Some(';') {
            return false;
        }
        if it.peek().is_none() {
            out.push(String::new());
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for v in [vec![""], vec!["a", "b c", "d;\"e\"\n"], vec!["", ""], vec!["x", ""]] {
            let s = escape_strings(&v);
            let mut back = vec![];
            assert!(unescape_strings(&s, &mut back), "{s}");
            assert_eq!(back, v, "{s}");
        }
    }

    #[test]
    fn errors_keep_parsed_items() {
        let mut out = vec![];
        assert!(!unescape_strings("a;\"b\" c", &mut out));
        assert_eq!(out, ["a", "b"]);
        assert_eq!(unescape_string("a\\"), None);
    }
}
