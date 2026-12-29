//! Custom-bed asset helpers from slic3r/Utils/FileHelp.cpp.

use std::{fs, io, path::Path};

/// True when a custom SVG texture or STL model exceeds the preset editor's
/// three-mebibyte limit. A file whose length cannot be read returns an error.
pub fn bed_asset_too_large(path: &Path) -> io::Result<bool> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Expected a regular bed asset file"));
    }
    Ok(metadata.len() > 3 * 1024 * 1024)
}

/// Presets serialize custom-bed paths using forward slashes on every platform.
pub fn portable_bed_asset_path(path: &str) -> String {
    path.replace('\\', "/")
}
