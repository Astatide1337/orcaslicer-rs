use std::io::{self, BufRead};

use orca_cloud::{Cloud, CloudError, OAuth, SessionStore, TokenFile, profile_id, resource_update_available};
use serde_json::{Value, json};

struct MockStore(std::cell::RefCell<Vec<u8>>);

impl SessionStore for MockStore {
    fn load(&self) -> io::Result<Vec<u8>> {
        Ok(self.0.borrow().clone())
    }

    fn save(&self, value: &[u8]) -> io::Result<()> {
        *self.0.borrow_mut() = value.to_vec();
        Ok(())
    }

    fn clear(&self) -> io::Result<()> {
        self.0.borrow_mut().clear();
        Ok(())
    }
}

fn replay(case: &Value) -> Value {
    let text = |key| case[key].as_str().unwrap_or_default();
    match text("op") {
        "profile_conflict" => {
            let root = std::path::Path::new(text("scratch"));
            let mut bundle = orca_presets::PresetBundle::default();
            let mut context = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
            let mut states = Vec::new();
            for row in case["profiles"].as_array().unwrap() {
                let name = row["name"].as_str().unwrap();
                let profile = orca_cloud::Profile {
                    id: row["id"].as_str().unwrap().into(),
                    name: name.into(),
                    updated_time: row["time"].as_i64().unwrap(),
                    created_time: 0,
                    content: json!({"type":"print","version":"02.05.00.01",
                        "inherits":row["parent"].as_str().unwrap_or_default(),
                        "wall_loops":row["walls"].as_i64().unwrap().to_string()}),
                };
                let pull = orca_cloud::Pull { upserts: vec![profile], ..orca_cloud::Pull::default() };
                orca_cloud::apply_profiles(&mut bundle, root, "mock", &pull, false, &mut context).unwrap();
                let Some(preset) = bundle.prints.presets.get(name) else {
                    states.push(Value::Null);
                    continue;
                };
                let path = if preset.inherits().is_empty() {
                    format!("process/base/{name}.json")
                } else {
                    format!("process/{name}.json")
                };
                let info = std::fs::read_to_string(root.join(&path).with_extension("info")).unwrap();
                let info: std::collections::BTreeMap<_, _> =
                    info.lines().filter_map(|line| line.split_once(" = ")).collect();
                states.push(json!({"id":preset.setting_id,"time":info["updated_time"].parse::<i64>().unwrap(),
                    "sync":info["sync_info"],"walls":preset.config.int("wall_loops"),"path":path}));
            }
            json!(states)
        }
        "seal" | "open" => {
            let token = TokenFile::new("unused".into(), "mock-host", "mock-user").unwrap();
            if text("op") == "seal" {
                json!(token.encode(text("secret").as_bytes()).ok())
            } else {
                json!(token.decode(text("sealed")).ok().and_then(|bytes| String::from_utf8(bytes).ok()))
            }
        }
        "id" => json!(profile_id(text("name"), text("user")).map(|id| id.to_string()).unwrap_or_default()),
        "release" => {
            let query = orca_cloud::ReleaseQuery {
                installation: case["iid"].as_str().unwrap_or_default(),
                version: case["current"].as_str().unwrap(),
                os: "linux",
                architecture: "x86_64",
                os_info: case["os_info"].as_str().unwrap_or_default(),
            };
            let endpoint = format!("{}/latest?channel=demo", case["endpoint"].as_str().unwrap());
            let signing = (case["signed"] == true).then_some((&b"mock"[..], 1700000000000));
            json!(orca_cloud::check_release(&endpoint, query, case["stable"] == true, signing).unwrap_or_default())
        }
        "version" => json!(resource_update_available(
            &text("current").parse().unwrap(),
            &text("offered").parse().unwrap(),
            case["patch"].as_bool().unwrap(),
        )),
        op => {
            assert!(text("endpoint").starts_with("http://127.0.0.1:"));
            let cloud = Cloud::new(text("endpoint")).unwrap();
            let result = match op {
                "pkce" | "refresh_token" => {
                    let store = MockStore(std::cell::RefCell::new(text("token").as_bytes().to_vec()));
                    let mut oauth = OAuth::new(text("endpoint"), "mock-key".into(), store).unwrap();
                    let result = if op == "pkce" {
                        oauth.exchange_code(text("code"), text("verifier"), "mock-state", "mock-state")
                    } else {
                        oauth.refresh()
                    };
                    result.map(|session| {
                        json!({"user":session.user_id(),"username":session.username(),
                        "nickname":session.nickname(),"avatar":session.avatar})
                    })
                }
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
