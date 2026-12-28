//! Thumbnail list of the `thumbnails` option (`GCode/Thumbnails.cpp`).

use crate::cxx::{getline_split, stream_f64};
use crate::enums::{ConfigEnum, GCodeThumbnailsFormat};
use crate::option::Vec2d;

/// Problems found in a thumbnail list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThumbnailErrors {
    pub invalid_value: bool,
    pub out_of_range: bool,
    pub invalid_extension: bool,
}

impl ThumbnailErrors {
    pub fn any(self) -> bool {
        self != Self::default()
    }

    /// `get_error_string`
    pub fn message(self) -> String {
        let mut s = String::new();
        if self.invalid_value {
            s += "\n - Invalid input format. Expected vector of dimensions in the following format: \"XxY/EXT, XxY/EXT, ...\"";
        }
        if self.out_of_range {
            s += "\n - Input value is out of range";
        }
        if self.invalid_extension {
            s += "\n - Some extension in the input is invalid";
        }
        s
    }
}

/// `make_and_check_thumbnail_list`: parses "XxY/EXT, XxY/EXT".
pub fn parse_list(s: &str, default_ext: &str) -> (Vec<(GCodeThumbnailsFormat, Vec2d)>, ThumbnailErrors) {
    let mut list = vec![];
    let mut errors = ThumbnailErrors::default();
    for item in getline_split(s, ',') {
        let (x, rest) = item.split_once('x').unwrap_or((item, ""));
        let mut parts = getline_split(rest, '/');
        let y = parts.next().unwrap_or("");
        if x.is_empty() || y.is_empty() {
            errors.invalid_value = true;
            continue;
        }
        let size = [stream_f64(x).value, stream_f64(y).value];
        if !size.iter().all(|v| 0.0 < *v && *v < 1000.0) {
            errors.out_of_range = true;
            continue;
        }
        let ext =
            parts.next().filter(|e| !e.is_empty()).unwrap_or(if default_ext.is_empty() { "PNG" } else { default_ext });
        let format = GCodeThumbnailsFormat::MAP
            .value(&ext.to_ascii_uppercase())
            .and_then(GCodeThumbnailsFormat::from_i32)
            .unwrap_or_else(|| {
                errors.invalid_extension = true;
                GCodeThumbnailsFormat::Png
            });
        list.push((format, size));
    }
    (list, errors)
}
