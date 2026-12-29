#[path = "../../crates/gui/src/colour/decompose.rs"]
mod decompose;

use std::io::{self, BufRead};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let resources = std::path::PathBuf::from(std::env::args_os().nth(1).ok_or("Expected resources directory")?);
    let entries =
        decompose::standards(&std::fs::read_to_string(resources.join("filament_mixing/standard_color_recipes.json"))?);
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut words = line.split_ascii_whitespace();
        let mode = words.next().ok_or("Expected mode")?;
        let target = words.next().and_then(decompose::rgb).ok_or("Expected target")?;
        let material = words.next().ok_or("Expected material")?;
        let material = if material == "-" { "" } else { material };
        let count: u32 = words.next().ok_or("Expected count")?.parse()?;
        let mut filaments = Vec::new();
        for slot in 1..=count {
            filaments.push(decompose::Filament {
                slot,
                color: words.next().ok_or("Expected color")?,
                material: words.next().ok_or("Expected filament type")?,
                mixed: words.next().ok_or("Expected mixed flag")? == "1",
            });
        }
        let result = if mode == "material" {
            decompose::recommend(target, &filaments, material)
        } else {
            decompose::standard(&entries, target, mode, material)
        };
        if let Some(recipe) = result {
            print!("{}", recipe.color);
            for c in recipe.components {
                print!(" {}:{}:{}:{}", c.slot, c.color, c.ratio, c.base);
            }
        }
        println!();
    }
    Ok(())
}
