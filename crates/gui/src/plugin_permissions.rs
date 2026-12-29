//! Stored grant syntax from PluginPermissionValidation.cpp.
use std::net::Ipv6Addr;

type Result<T> = std::result::Result<T, &'static str>;

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

pub fn filesystem(raw: &str, windows: bool) -> Result<&str> {
    let value = trim(raw);
    if value.is_empty() || value.contains('\0') {
        return Err("A file system permission cannot be empty or contain a null character.");
    }
    let separator = |c| c == '/' || (windows && c == '\\');
    if let Some((prefix, rest)) = value.split_once('*')
        && (!rest.is_empty() || !prefix.ends_with(separator))
    {
        return Err("A file system permission may use * only as the final tree marker.");
    }
    if value.split(separator).any(|part| part == "..") {
        return Err("A file system permission cannot contain a .. path component.");
    }
    let absolute = if windows {
        let drive_root = if let [drive, b':', sep, ..] = value.as_bytes() {
            drive.is_ascii_alphabetic() && separator(char::from(*sep))
        } else {
            false
        };
        drive_root
            || value.split(separator).take(4).collect::<Vec<_>>().as_slice().split_first().is_some_and(
                |(first, tail)| {
                    first.is_empty()
                        && matches!(tail, [second, server, share]
                    if second.is_empty() && !server.is_empty() && !share.is_empty())
                },
            )
    } else {
        value.starts_with('/')
    };
    absolute.then_some(value).ok_or("A file system permission must be an absolute path on this computer.")
}

fn port(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|c| c.is_ascii_digit()) && value.parse::<u16>().is_ok()
}

fn clean_network(raw: &str) -> Result<&str> {
    let value = trim(raw);
    if value.is_empty() || value.bytes().any(|c| c.is_ascii_control() || c == b'*') {
        return Err("Network permissions cannot be empty or include wildcards or control characters.");
    }
    Ok(value)
}

fn ipv6(host: &str) -> bool {
    host.parse::<Ipv6Addr>().is_ok()
}

fn host(value: &str) -> bool {
    !value.is_empty()
        && !value.contains([' ', '/', '?', '#', '@', '\\', '[', ']', '(', ')', '\'', '"', ',', ';', '*', '%'])
        && (!value.contains(':') || ipv6(value))
}

fn bracketed(value: &str) -> Option<&str> {
    let (address, rest) = value.strip_prefix('[')?.split_once(']')?;
    (ipv6(address) && (rest.is_empty() || rest.strip_prefix(':').is_some_and(port))).then_some(address)
}

pub fn network(raw: &str) -> Result<String> {
    let value = clean_network(raw)?;
    let error = "Enter a full http:// or https:// URL with a host name or IP address.";
    let (scheme, tail) = value.split_once("://").ok_or(error)?;
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return Err(error);
    }
    let authority = tail.split(['/', '?', '#']).next().unwrap_or_default();
    let name = if authority.starts_with('[') {
        let address = bracketed(authority).ok_or(error)?;
        format!("[{}]", address.to_ascii_lowercase())
    } else {
        let name = if let Some((name, number)) = authority.split_once(':') {
            if !port(number) || name.contains(':') {
                return Err(error);
            }
            name
        } else {
            authority
        };
        if !host(name) {
            return Err(error);
        }
        name.to_ascii_lowercase()
    };
    Ok(format!("{scheme}://{name}"))
}

fn legacy_tuple(value: &str) -> bool {
    let Some(body) = value.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else { return false };
    let Some((name, fields)) = body.split_once(',') else { return false };
    let name = trim(name);
    let name = match name.as_bytes().first() {
        Some(b'\'') => name.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')),
        Some(b'"') => name.strip_prefix('"').and_then(|s| s.strip_suffix('"')),
        _ => Some(name),
    };
    let mut fields = fields.split(',').map(trim);
    name.is_some_and(host)
        && fields.next().is_some_and(port)
        && fields.all(|field| !field.is_empty() && field.bytes().all(|c| c.is_ascii_digit()))
}

pub fn socket(raw: &str) -> Result<String> {
    let value = clean_network(raw)?;
    if value.contains("://") {
        return network(value);
    }
    let valid = if value.starts_with('(') {
        legacy_tuple(value)
    } else if value.starts_with('[') {
        bracketed(value).is_some()
    } else if let Some((name, number)) = value.split_once(':') {
        if number.contains(':') { ipv6(value) && host(value) } else { host(name) && port(number) }
    } else {
        host(value)
    };
    valid.then(|| value.to_owned()).ok_or("Enter a host or IP address with an optional port.")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Inputs and saved forms from test_plugin_permission_validation.cpp.
    #[test]
    fn reference_filesystem_permissions() {
        for value in ["/", "/tmp", "/tmp/dir/*", "/*", "/tmp/...", "/tmp/a..b"] {
            assert_eq!(filesystem(value, false), Ok(value));
        }
        assert_eq!(filesystem("  /tmp/dir/*  ", false), Ok("/tmp/dir/*"));
        for value in [
            r"C:\tmp",
            "c:/tmp/dir",
            r"\\server\share",
            r"\\server\share\*",
            r"C:\tmp\*",
            r"C:\tmp/*",
            r"C:\tmp\...",
            r"C:\tmp\a..b",
        ] {
            assert_eq!(filesystem(value, true), Ok(value));
        }
        for value in [
            "*",
            "/tmp/*/logs",
            "/tmp/*logs",
            "/tmp/log*",
            "/tmp/a*b",
            "/tmp/*/",
            "/..",
            "/tmp/..",
            "/tmp/../etc",
            "/tmp/dir/../file",
            "",
            "   ",
            "tmp/dir",
            r"C:\tmp",
            "/tmp/\0",
        ] {
            assert!(filesystem(value, false).is_err_and(|error| !error.is_empty()), "{value}");
        }
        for value in [
            r"\\server",
            r"\\server\",
            r"  \\server  ",
            r"\server\share",
            r"C:\tmp\*\",
            r"C:\tmp\*.txt",
            r"C:\tmp*",
            r"C:\tmp\a*b",
            r"C:\..",
            r"C:\tmp\..",
            r"C:\tmp\..\etc",
            r"tmp\dir",
            r"C:tmp",
        ] {
            assert!(filesystem(value, true).is_err_and(|error| !error.is_empty()), "{value}");
        }
    }

    #[test]
    fn reference_network_permissions() {
        for (value, expected) in [
            ("http://[2001:DB8::1]:8080/path?q=1", "http://[2001:db8::1]"),
            ("HTTPS://[::1]:443", "https://[::1]"),
            ("http://[::1]", "http://[::1]"),
            ("https://Example.COM:8443/a/b?q=1#frag", "https://example.com"),
            ("  http://example.com/path  ", "http://example.com"),
            ("http://example.com", "http://example.com"),
            ("http://example.com:65535", "http://example.com"),
            ("http://[::1]:65535", "http://[::1]"),
            ("http://example.com:0", "http://example.com"),
            ("http://[::1]:0", "http://[::1]"),
        ] {
            assert_eq!(network(value).as_deref(), Ok(expected));
        }
        for value in [
            "http://user@example.com",
            "http://user:secret@example.com",
            "https://@example.com",
            "http://example.com:",
            "http://example.com:abc",
            "http://example.com:80x",
            "http://example.com:80:90",
            "http://example.com:65536",
            "http://example.com:999999999999999999999999999999",
            "http://[::1]:65536",
            "http://[::1]:999999999999999999999999999999",
            "http://:80",
            "http://[::1",
            "http://[::1]x",
            "http://[::1]:",
            "http://[::1]:abc",
            "http://[]",
            "http://::1",
            "http://[::1]]",
            r"http://example.com\path",
            "ftp://example.com",
            "file:///tmp/plugin.py",
            "example.com",
            "http://",
            "http:///path",
            "http://*.example.com",
            "http://exa\nmple.com",
            "",
        ] {
            assert!(network(value).is_err_and(|error| !error.is_empty()), "{value}");
        }
    }

    #[test]
    fn reference_socket_permissions() {
        for value in [
            "api.example.com",
            "192.168.45.6:443",
            "[::1]",
            "[2001:db8::1]:443",
            "2001:db8::1",
            "('api.example.com', 443)",
            "(\"api.example.com\", 443, 0, 0)",
            "('2001:db8::1', 443)",
            "('api.example.com', 8443)",
            "api.example.com:8443",
            "other.example.com",
        ] {
            assert_eq!(socket(value).as_deref(), Ok(value));
        }
        for (value, expected) in [
            ("  api.example.com:8080  ", "api.example.com:8080"),
            ("HTTPS://Example.COM:8443/a/b?q=1#frag", "https://example.com"),
            ("http://[2001:db8::1]:8080/path", "http://[2001:db8::1]"),
        ] {
            assert_eq!(socket(value).as_deref(), Ok(expected));
        }
        for value in [
            "http://user@example.com",
            "http://example.com:",
            "http://example.com:65536",
            "http://[::1",
            "ftp://example.com",
            "file:///tmp/plugin.py",
            "",
            "   ",
            "api\n.example.com",
            "api.example.com/path",
            "api.example.com?query",
            "api.example.com#fragment",
            "user@api.example.com",
            "api.example.com:",
            "api.example.com:abc",
            "api.example.com:65536",
            "api.example.com:80:90",
            ":",
            "2001:db8:::1",
            "2001:db8:1",
            "[]",
            "[api.example.com]",
            "[::1",
            "[::1]x",
            "[::1]:",
            "[::1]:abc",
            "('api.example.com')",
            "('api.example.com', )",
            "('api.example.com', 443",
            "('api.example.com', abc)",
            "('', 443)",
            r"api.example.com\path",
            "*.example.com",
            "(api.example.com)",
        ] {
            assert!(socket(value).is_err_and(|error| !error.is_empty()), "{value}");
        }
    }
}
