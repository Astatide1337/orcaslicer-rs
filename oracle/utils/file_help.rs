#[path = "../../crates/presets/src/bed_asset.rs"]
mod bed_asset;

use std::{
    io::{self, BufRead},
    path::Path,
};

fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let path = line?;
        let size = match bed_asset::bed_asset_too_large(Path::new(&path)) {
            Ok(true) => "large",
            Ok(false) => "ok",
            Err(_) => "error",
        };
        println!("{size}\t{}", bed_asset::portable_bed_asset_path(&path));
    }
    Ok(())
}
