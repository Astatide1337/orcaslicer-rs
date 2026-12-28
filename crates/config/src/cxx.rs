//! Number and string conversions with the exact semantics of the C++ standard
//! library calls upstream uses (libstdc++ streams, glibc `sscanf`/`printf`).
//!
//! Configuration text is user data written by the original program, so accepted
//! inputs and printed digits both have to match.

/// Whitespace as `isspace` sees it in the "C" locale.
pub fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `boost::trim` in the "C" locale.
pub fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_ascii() && is_space(c as u8))
}

/// Repeated `std::getline(stream, item, sep)`: no trailing empty item, and
/// nothing at all for an empty string.
pub fn getline_split(s: &str, sep: char) -> impl Iterator<Item = &str> {
    let mut rest = (!s.is_empty()).then_some(s);
    std::iter::from_fn(move || {
        let cur = rest?;
        match cur.find(sep) {
            Some(i) => {
                let tail = &cur[i + sep.len_utf8()..];
                rest = (!tail.is_empty()).then_some(tail);
                Some(&cur[..i])
            }
            None => {
                rest = None;
                Some(cur)
            }
        }
    })
}

/// Result of a formatted stream extraction: the value libstdc++ stores and
/// whether the stream's fail bit stays clear.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Extracted<T> {
    pub value: T,
    pub ok: bool,
}

/// `std::istringstream(s) >> double`.
///
/// Extraction from an exhausted stream leaves the C++ variable untouched;
/// callers that would read an uninitialised variable get 0 here.
pub fn stream_f64(s: &str) -> Extracted<f64> {
    let b = s.as_bytes();
    let mut i = b.iter().take_while(|c| is_space(**c)).count();
    let start = i;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let (mut mantissa, mut dot, mut sci) = (false, false, false);
    while i < b.len() {
        match b[i] {
            b'0'..=b'9' => mantissa = true,
            b'.' if !dot && !sci => dot = true,
            b'e' | b'E' if !sci && mantissa => {
                sci = true;
                if i + 1 < b.len() && (b[i + 1] == b'+' || b[i + 1] == b'-') {
                    i += 1;
                }
            }
            _ => break,
        }
        i += 1;
    }
    match s[start..i].parse::<f64>() {
        Ok(v) if v.is_infinite() => Extracted { value: f64::MAX.copysign(v), ok: false },
        Ok(v) => Extracted { value: v, ok: true },
        Err(_) => Extracted { value: 0.0, ok: false },
    }
}

/// `std::istringstream(s) >> int`.
pub fn stream_i32(s: &str) -> Extracted<i32> {
    let b = s.as_bytes();
    let mut i = b.iter().take_while(|c| is_space(**c)).count();
    let mut negative = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        negative = b[i] == b'-';
        i += 1;
    }
    let digits = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return Extracted { value: 0, ok: false };
    }
    let mut v: i64 = 0;
    for d in &b[i..i + digits] {
        v = (v * 10 + i64::from(d - b'0')).min(1 << 40);
    }
    let v = if negative { -v } else { v };
    match i32::try_from(v) {
        Ok(value) => Extracted { value, ok: true },
        Err(_) => Extracted { value: if negative { i32::MIN } else { i32::MAX }, ok: false },
    }
}

/// Signed decimal prefix accepted by std::stol, including leading whitespace.
pub(crate) fn integer(s: &str) -> Option<i64> {
    let s = s.trim_ascii_start();
    let start = usize::from(s.starts_with(['+', '-']));
    let n = s[start..].bytes().take_while(u8::is_ascii_digit).count();
    s[..start + n].parse().ok()
}

/// C `atoi`, saturating where C leaves overflow undefined.
pub fn atoi(s: &str) -> i32 {
    stream_i32(s).value
}

/// Longest `strtod` prefix as read by `scanf("%lf")`; returns the value and
/// the number of bytes used.
pub(crate) fn scan_f64(b: &[u8]) -> Option<(f64, usize)> {
    let mut i = 0;
    let mut sign = 1.0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        if b[i] == b'-' {
            sign = -1.0;
        }
        i += 1;
    }
    let lower = |k: usize| b.get(k).map(u8::to_ascii_lowercase);
    let word = |at: usize, w: &[u8]| (0..w.len()).all(|k| lower(at + k) == Some(w[k]));
    if word(i, b"infinity") {
        return Some((sign * f64::INFINITY, i + 8));
    }
    if word(i, b"inf") {
        return Some((sign * f64::INFINITY, i + 3));
    }
    if word(i, b"nan") {
        return Some((f64::NAN, i + 3));
    }
    if lower(i) == Some(b'0') && lower(i + 1) == Some(b'x') {
        i += 2;
        let (mut v, mut exp, mut digits, mut dot) = (0f64, 0i32, 0, false);
        while let Some(c) = b.get(i) {
            if let Some(d) = (*c as char).to_digit(16) {
                v = v * 16.0 + f64::from(d);
                digits += 1;
                if dot {
                    exp -= 4;
                }
            } else if *c == b'.' && !dot {
                dot = true;
            } else {
                break;
            }
            i += 1;
        }
        if digits == 0 {
            return None;
        }
        if lower(i) == Some(b'p') {
            let mut j = i + 1;
            let neg = b.get(j) == Some(&b'-');
            if matches!(b.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            let n = b[j..].iter().take_while(|c| c.is_ascii_digit()).count();
            if n == 0 {
                return None;
            }
            let e = std::str::from_utf8(&b[j..j + n]).ok()?.parse::<i32>().unwrap_or(99_999);
            exp += if neg { -e } else { e };
            i = j + n;
        }
        return Some((sign * v * 2f64.powi(exp), i));
    }
    let start = i;
    let (mut digits, mut dot) = (0, false);
    while let Some(c) = b.get(i) {
        match c {
            b'0'..=b'9' => digits += 1,
            b'.' if !dot => dot = true,
            _ => break,
        }
        i += 1;
    }
    if digits == 0 {
        return None;
    }
    if lower(i) == Some(b'e') {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let n = b[j..].iter().take_while(|c| c.is_ascii_digit()).count();
        // scanf cannot push back more than one character, so "1e" fails.
        if n == 0 {
            return None;
        }
        i = j + n;
    }
    let v = std::str::from_utf8(&b[start..i]).ok()?.parse::<f64>().ok()?;
    Some((sign * v, i))
}

/// `sscanf(s, " %lf <sep> %lf [<sep> %lf] %c", ...) == N`: exactly N numbers
/// separated by `sep` and nothing but whitespace after them.
pub fn scan_numbers<const N: usize>(s: &str, sep: u8) -> Option<[f64; N]> {
    let b = s.as_bytes();
    let b = &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())];
    let skip = |mut i: usize| {
        while i < b.len() && is_space(b[i]) {
            i += 1;
        }
        i
    };
    let mut out = [0.0; N];
    let mut i = 0;
    for (k, slot) in out.iter_mut().enumerate() {
        i = skip(i);
        if k > 0 {
            if b.get(i) != Some(&sep) {
                return None;
            }
            i = skip(i + 1);
        }
        let (v, used) = scan_f64(&b[i..])?;
        *slot = v;
        i += used;
    }
    (skip(i) == b.len()).then_some(out)
}

/// `printf("%.*g")`, which is also `std::ostream << double` with that precision.
pub fn format_g(v: f64, precision: usize) -> String {
    if v.is_nan() {
        return if v.is_sign_negative() { "-nan" } else { "nan" }.into();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.into();
    }
    let p = precision.max(1);
    let e = format!("{:.*e}", p - 1, v);
    let (mantissa, exp) = e.split_once('e').expect("LowerExp always prints an exponent");
    let exp: i32 = exp.parse().expect("LowerExp prints a decimal exponent");
    let strip = |s: &str| -> String {
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
    };
    if exp < -4 || exp >= p as i32 {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", strip(mantissa), exp.abs())
    } else {
        strip(&format!("{:.*}", (p as i32 - 1 - exp).max(0) as usize, v))
    }
}

/// `std::ostringstream << double` with default formatting.
pub fn ostream_f64(v: f64) -> String {
    format_g(v, 6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_extraction_stops_like_libstdcxx() {
        let f = |s| {
            let e = stream_f64(s);
            (e.value, e.ok)
        };
        assert_eq!(f(" 1.5%"), (1.5, true));
        assert_eq!(f("1e"), (0.0, false));
        assert_eq!(f("1e5x"), (1e5, true));
        assert_eq!(f("."), (0.0, false));
        assert_eq!(f("0x10"), (0.0, true));
        assert_eq!(f("1e999"), (f64::MAX, false));
        assert_eq!(f("nan"), (0.0, false));
        assert_eq!(stream_i32("1.5"), Extracted { value: 1, ok: true });
        assert_eq!(stream_i32("99999999999"), Extracted { value: i32::MAX, ok: false });
    }

    #[test]
    fn g_format() {
        for (v, s) in [
            (0.1, "0.1"),
            (1e6, "1e+06"),
            (123456.7, "123457"),
            (0.0001, "0.0001"),
            (0.00001234567, "1.23457e-05"),
            (-0.0, "-0"),
            (999999.5, "1e+06"),
            (100000.0, "100000"),
        ] {
            assert_eq!(ostream_f64(v), s);
        }
    }

    #[test]
    fn scanf_reads_hex_like_glibc() {
        assert_eq!(scan_numbers::<2>("100x200", b'x'), Some([100.0, 200.0]));
        // "0x200" is one hexadecimal number, so the pair is incomplete.
        assert_eq!(scan_numbers::<2>("0x200", b'x'), None);
        assert_eq!(scan_numbers::<2>(" 1 , 2 ", b','), Some([1.0, 2.0]));
        assert_eq!(scan_numbers::<2>("1,2,3", b','), None);
    }

    #[test]
    fn getline_has_no_trailing_item() {
        let v = |s| getline_split(s, ',').collect::<Vec<_>>();
        assert_eq!(v("a,b,"), ["a", "b"]);
        assert_eq!(v(",a"), ["", "a"]);
        assert!(v("").is_empty());
    }
}
