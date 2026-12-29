#[path = "../../crates/i18n/src/ascii_fold.rs"]
mod ascii_fold;
#[path = "../../crates/i18n/src/ascii_table.rs"]
mod ascii_table;

use std::io::{self, BufRead};

fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let line = line?;
        let (flag, text) = line.split_at(1);
        println!("{}", ascii_fold::fold_utf8_to_ascii(text, flag == "1"));
    }
    Ok(())
}
