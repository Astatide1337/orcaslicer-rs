use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    thread,
    time::{Duration, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use orca_cloud::{OAuth, Profile, Pull, TokenFile, VendorUpdater, apply_profiles};
use orca_config::{SubstitutionContext, SubstitutionRule};
use orca_presets::PresetBundle;
use ring::digest;
use serde_json::{Value, json};

type TestResult = orca_presets::Result<()>;

fn context() -> SubstitutionContext {
    SubstitutionContext::new(SubstitutionRule::Enable)
}

fn request(stream: &mut TcpStream) -> io::Result<(String, String, Vec<u8>)> {
    stream.set_read_timeout(Some(Duration::from_secs(8)))?;
    let mut input = BufReader::new(stream);
    let mut line = String::new();
    input.read_line(&mut line)?;
    let request = line.trim_end().to_owned();
    let mut headers = String::new();
    let mut length = 0;
    loop {
        line.clear();
        if input.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().expect("valid Content-Length");
        }
        headers.push_str(&line);
    }
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    Ok((request, headers.to_ascii_lowercase(), body))
}

fn respond(stream: &mut TcpStream, status: &str, body: &[u8]) -> io::Result<()> {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
    stream.write_all(body)
}

fn real_version() -> String {
    "2.5.0.1".into()
}

#[test]
fn browser_exchange_refresh_timer_and_logout() -> TestResult {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let endpoint = format!("http://{}", server.local_addr()?);
    let request_task = thread::spawn(move || -> io::Result<()> {
        for iteration in 0..3 {
            let (mut stream, _) = server.accept()?;
            let (request_line, headers, body) = request(&mut stream)?;
            let value: Value = serde_json::from_slice(&body)?;
            assert!(headers.contains("apikey: mock-key\r\n"));
            let expiry = URL_SAFE_NO_PAD.encode(br#"{"exp":2000}"#);
            let access = format!("mock.{expiry}.unsigned");
            match iteration {
                0 => {
                    assert_eq!(request_line, "POST /auth/v1/token?grant_type=pkce HTTP/1.1");
                    assert_eq!(value["auth_code"], "mock-code");
                    assert_eq!(value["code_verifier"].as_str().unwrap().len(), 43);
                }
                1 => {
                    assert_eq!(request_line, "POST /auth/v1/token?grant_type=refresh_token HTTP/1.1");
                    assert_eq!(value["refresh_token"], "mock-refresh-0");
                }
                _ => {
                    assert_eq!(request_line, "POST /auth/v1/logout?scope=local HTTP/1.1");
                    assert!(headers.contains("authorization: bearer mock."));
                    assert_eq!(value["refresh_token"], "mock-refresh-1");
                    respond(&mut stream, "500 Server Error", b"{}")?;
                    break;
                }
            }
            respond(
                &mut stream,
                "200 OK",
                json!({"access_token":access,"refresh_token":format!("mock-refresh-{iteration}"),
                "user":{"id":"user","user_metadata":{"username":"mock"}}})
                .to_string()
                .as_bytes(),
            )?;
        }
        Ok(())
    });
    let profile = tempfile::tempdir()?;
    let store_path = profile.path().join("refresh.sec");
    let store = TokenFile::new(store_path.clone(), "mock-host", "mock-user")?;
    let mut oauth = OAuth::new(&endpoint, "mock-key".into(), store)?.with_profile_directory(profile.path());
    let browser = oauth.begin_browser_login("google", Some(0))?;
    let args = browser.authorization_url.query_pairs().collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(browser.authorization_url.path(), "/auth/v1/authorize");
    let redirect = url::Url::parse(&args["redirect_to"])?;
    let port = redirect.port().unwrap();
    let state = args["state"].to_string();
    let callback = thread::spawn(move || -> io::Result<String> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
        stream.set_read_timeout(Some(Duration::from_secs(8)))?;
        write!(stream, "GET /callback?code=mock-code&state={state} HTTP/1.1\r\nHost: localhost\r\n\r\n")?;
        let mut body = String::new();
        stream.read_to_string(&mut body)?;
        Ok(body)
    });
    let mut session = browser.finish(&mut oauth, Duration::from_secs(8), || false)?;
    assert!(callback.join().unwrap()?.starts_with("HTTP/1.1 200"));
    assert_eq!(session.refresh_after(UNIX_EPOCH), Some(Duration::from_secs(1100)));
    assert!(!oauth.refresh_if_due(&mut session, UNIX_EPOCH)?);
    assert!(oauth.refresh_if_due(&mut session, UNIX_EPOCH + Duration::from_secs(1100))?);
    let mut session = Some(session);
    assert!(oauth.logout(&mut session, true).is_err());
    assert!(session.is_none() && !store_path.exists());
    request_task.join().unwrap()?;
    Ok(())
}

fn sync_profile(name: &str, timestamp: i64, walls: i32) -> Profile {
    Profile {
        id: format!("cloud-{name}"),
        name: name.into(),
        updated_time: timestamp,
        created_time: 0,
        content: json!({"type":"print","version":real_version(),"wall_loops":walls.to_string(),"inherits":""}),
    }
}

#[test]
fn profile_pull_preserves_local_newer_and_applies_remote_newer_then_removes() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut bundle = PresetBundle::default();
    let pull = |time, walls| Pull { upserts: vec![sync_profile("Synced", time, walls)], ..Pull::default() };
    let saved = apply_profiles(&mut bundle, root.path(), "mock", &pull(10, 2), false, &mut context())?;
    assert_eq!(saved.saved, 1, "skipped {:?}", saved.skipped);
    let file = root.path().join("process/base/Synced.json");
    assert!(file.is_file());
    let kept = apply_profiles(&mut bundle, root.path(), "mock", &pull(9, 5), false, &mut context())?;
    assert_eq!(kept.kept, 1);
    assert!(fs::read_to_string(file.with_extension("info"))?.contains("sync_info = update"));
    let updated = apply_profiles(&mut bundle, root.path(), "mock", &pull(17, 4), false, &mut context())?;
    assert_eq!(updated.saved, 1);
    let mut loaded = PresetBundle::default();
    assert!(loaded.load_user_folder(root.path(), &mut context())?.is_empty());
    assert_eq!(loaded.prints.presets["Synced"].config.int("wall_loops"), Some(4));
    let deleted = Pull { deletes: vec!["cloud-Synced".into()], ..Pull::default() };
    assert_eq!(apply_profiles(&mut loaded, root.path(), "mock", &deleted, false, &mut context())?.removed, 1);
    assert!(!file.exists());
    Ok(())
}

fn vendor_archive(root: &Path) -> orca_presets::Result<Vec<u8>> {
    fs::create_dir_all(root.join("Demo"))?;
    fs::write(
        root.join("Demo.json"),
        json!({"name":"Demo","version":"2.5.0.9",
        "process_list":[{"name":"Test","sub_path":"process.json"}]})
        .to_string(),
    )?;
    fs::write(root.join("Demo/process.json"), r#"{"name":"Test","instantiation":"true","wall_loops":"3"}"#)?;
    PresetBundle::generate_vendor_cache(root, "Demo", root)?;
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    zip.start_file("Demo.opc", zip::write::SimpleFileOptions::default())?;
    zip.write_all(&fs::read(root.join("Demo.opc"))?)?;
    Ok(zip.finish()?.into_inner())
}

#[test]
fn vendor_download_checks_version_and_checksum_before_replacing() -> TestResult {
    let old = tempfile::tempdir()?;
    let data = vendor_archive(old.path())?;
    let old_cache = fs::read(old.path().join("Demo.opc"))?;
    let checksum: String =
        digest::digest(&digest::SHA256, &data).as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = server.local_addr()?;
    let reply =
        json!({"vendor_version":"2.5.0.9","download_url":format!("http://{address}/artifact"),"sha256":checksum});
    let server = thread::spawn(move || -> io::Result<()> {
        for i in 0..3 {
            let (mut stream, _) = server.accept()?;
            let (line, _, _) = request(&mut stream)?;
            if i == 0 {
                assert_eq!(line, "GET /updates?vendor=Demo&orca_version=2.5.5 HTTP/1.1");
                respond(&mut stream, "200 OK", reply.to_string().as_bytes())?;
            } else {
                assert_eq!(line, "GET /artifact HTTP/1.1");
                respond(&mut stream, "200 OK", &data)?;
            }
        }
        Ok(())
    });
    let install = tempfile::tempdir()?;
    let client = VendorUpdater::new(&format!("http://{address}/updates"))?;
    let mut offer = client.check("Demo", "2.5.5", "2.5.0.1")?.unwrap();
    client.install(install.path(), "Demo", &offer, &mut context())?;
    assert_eq!(fs::read(install.path().join("Demo.opc"))?, old_cache);
    offer.sha256 = Some("0".repeat(64));
    assert!(client.install(install.path(), "Demo", &offer, &mut context()).is_err());
    assert_eq!(fs::read(install.path().join("Demo.opc"))?, old_cache);
    server.join().unwrap()?;
    Ok(())
}

#[test]
#[ignore = "spawned by refresh_rotation_serializes_processes"]
fn child_refresh() -> TestResult {
    let profile = std::env::var("ORCA_REFRESH_TEST_PROFILE")?;
    let endpoint = std::env::var("ORCA_REFRESH_TEST_ENDPOINT")?;
    assert!(endpoint.starts_with("http://127.0.0.1:"));
    let root = Path::new(&profile);
    let store = TokenFile::new(root.join("refresh.sec"), "mock-host", "mock-user")?;
    OAuth::new(&endpoint, "mock-key".into(), store)?.with_profile_directory(root).refresh()?;
    Ok(())
}

#[test]
fn refresh_rotation_serializes_processes() -> TestResult {
    let profile = tempfile::tempdir()?;
    let store = TokenFile::new(profile.path().join("refresh.sec"), "mock-host", "mock-user")?;
    store.save(b"mock-token-0")?;
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let endpoint = format!("http://{}", server.local_addr()?);
    let mock = thread::spawn(move || -> io::Result<()> {
        for step in 0..2 {
            let (mut stream, _) = server.accept()?;
            let (path, _, body) = request(&mut stream)?;
            assert_eq!(path, "POST /auth/v1/token?grant_type=refresh_token HTTP/1.1");
            let request: Value = serde_json::from_slice(&body)?;
            assert_eq!(request["refresh_token"], format!("mock-token-{step}"));
            thread::sleep(Duration::from_millis(120));
            respond(
                &mut stream,
                "200 OK",
                json!({"access_token":"mock-access",
                "refresh_token":format!("mock-token-{}",step+1),"user":{"id":"mock"}})
                .to_string()
                .as_bytes(),
            )?;
        }
        Ok(())
    });
    let spawn = || -> io::Result<_> {
        std::process::Command::new(std::env::current_exe()?)
            .args(["--ignored", "--exact", "child_refresh"])
            .env("ORCA_REFRESH_TEST_PROFILE", profile.path())
            .env("ORCA_REFRESH_TEST_ENDPOINT", &endpoint)
            .spawn()
    };
    let mut first = spawn()?;
    let mut second = spawn()?;
    assert!(first.wait()?.success());
    assert!(second.wait()?.success());
    mock.join().unwrap()?;
    let secret: Value = serde_json::from_slice(&store.load()?)?;
    assert_eq!(secret["refresh_token"], "mock-token-2");
    Ok(())
}

#[test]
fn expired_cursor_applies_full_snapshot_without_advancing_on_no_change() -> TestResult {
    let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let endpoint = format!("http://{}", server.local_addr()?);
    let mock = thread::spawn(move || -> io::Result<()> {
        for (url, code, body) in [
            ("/api/v1/sync/pull?cursor=12", "410 Gone", Value::Null),
            ("/api/v1/sync/pull", "200 OK", json!({"next_cursor":14,"upserts":[sync_profile("Fresh",14,7)]})),
            ("/api/v1/sync/pull?cursor=14", "304 Not Modified", Value::Null),
        ] {
            let (mut stream, _) = server.accept()?;
            let (line, _, _) = request(&mut stream)?;
            assert_eq!(line, format!("GET {url} HTTP/1.1"));
            let bytes = if body.is_null() { String::new() } else { body.to_string() };
            respond(&mut stream, code, bytes.as_bytes())?;
        }
        Ok(())
    });
    let root = tempfile::tempdir()?;
    let mut bundle = PresetBundle::default();
    let local = Pull { upserts: vec![sync_profile("Deleted", 11, 2)], ..Pull::default() };
    apply_profiles(&mut bundle, root.path(), "mock", &local, false, &mut context())?;
    let cloud = orca_cloud::Cloud::new(&endpoint)?;
    let (cursor, stats) = cloud.sync_profiles(
        "mock",
        12,
        orca_cloud::ProfileFolder { root: root.path(), account: "mock", bundle: &mut bundle },
        &mut context(),
    )?;
    assert_eq!((cursor, stats.removed, stats.saved), (14, 1, 1));
    let (cursor, stats) = cloud.sync_profiles(
        "mock",
        cursor,
        orca_cloud::ProfileFolder { root: root.path(), account: "mock", bundle: &mut bundle },
        &mut context(),
    )?;
    assert_eq!((cursor, stats.removed, stats.saved), (14, 0, 0));
    assert!(root.path().join("process/base/Fresh.json").is_file());
    mock.join().unwrap()?;
    Ok(())
}
