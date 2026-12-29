use std::io::{self, BufRead};

fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let response: String = serde_json::from_str(&line?)?;
        let output = orca_hosts::parse_creality_cfs_response(&response).map(|slots| {
            slots
                .into_iter()
                .map(|slot| serde_json::json!({"slot":slot.slot,"material":slot.material,"color":slot.color}))
                .collect::<Vec<_>>()
        });
        println!("{}", serde_json::to_string(&output)?);
    }
    Ok(())
}
