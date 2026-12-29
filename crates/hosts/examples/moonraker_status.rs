use orca_hosts::MoonrakerStatus;
use serde_json::Value;
use std::io::{self, BufRead};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for line in io::stdin().lock().lines() {
        let input: Value = serde_json::from_str(&line?)?;
        let mut status = MoonrakerStatus::default();
        status.storage = input["storage"].as_bool().unwrap_or_default();
        status.objects = serde_json::from_value(input["objects"].clone())?;
        for update in input["updates"].as_array().into_iter().flatten() {
            status.update(update);
        }
        let mut report = status.report(0);
        report.as_object_mut().expect("status object").remove("t_utc");
        println!("{report}");
    }
    Ok(())
}
