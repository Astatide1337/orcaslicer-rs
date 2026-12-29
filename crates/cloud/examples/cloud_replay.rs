use std::io::{self, BufRead};

use orca_cloud::{Cloud, CloudError, TokenFile, profile_id, resource_update_available};
use serde_json::{Value, json};

fn replay(case: &Value) -> Value {
    let text = |key| case[key].as_str().unwrap_or_default();
    match text("op") {
        "seal" | "open" => {
            let token = TokenFile::new("unused".into(), "mock-host", "mock-user").unwrap();
            if text("op") == "seal" {
                json!(token.encode(text("secret").as_bytes()).ok())
            } else {
                json!(token.decode(text("sealed")).ok().and_then(|bytes| String::from_utf8(bytes).ok()))
            }
        }
        "id" => json!(profile_id(text("name"), text("user")).map(|id| id.to_string()).unwrap_or_default()),
        "version" => json!(resource_update_available(
            &text("current").parse().unwrap(),
            &text("offered").parse().unwrap(),
            case["patch"].as_bool().unwrap(),
        )),
        op => {
            assert!(text("endpoint").starts_with("http://127.0.0.1:"));
            let cloud = Cloud::new(text("endpoint")).unwrap();
            let result = match op {
                "pull" => {
                    cloud.pull("mock-token", case["cursor"].as_i64().unwrap_or_default()).map(|value| json!(value))
                }
                "push" => cloud
                    .push(
                        "mock-token",
                        text("id"),
                        text("name"),
                        &case["content"],
                        text("cursor"),
                        case["force"].as_bool().unwrap_or_default(),
                    )
                    .map(|value| json!(value)),
                "delete" => cloud.delete("mock-token", text("id")).map(|_| json!(true)),
                _ => panic!("unknown mock operation"),
            };
            match result {
                Ok(value) => value,
                Err(CloudError::Http(code)) => json!({"status":code}),
                Err(_) => Value::Null,
            }
        }
    }
}

fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        println!("{}", replay(&serde_json::from_str(&line?).unwrap()));
    }
    Ok(())
}
