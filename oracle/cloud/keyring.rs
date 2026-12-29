//! Compile with rustc and run only inside a private Secret Service session.

use std::io;

trait SessionStore {
    fn load(&self) -> io::Result<Vec<u8>>;
    fn save(&self, session: &[u8]) -> io::Result<()>;
    fn clear(&self) -> io::Result<()>;
}

#[path = "../../crates/cloud/src/secret_service.rs"]
mod secret_service;

fn main() -> io::Result<()> {
    assert_eq!(std::env::var("ORCA_PRIVATE_SECRET_SERVICE").as_deref(), Ok("1"));
    let store = secret_service::SecretService;
    assert!(store.load().is_err());
    store.save(b"mock-session")?;
    assert_eq!(store.load()?, b"mock-session");
    store.save(b"mock-rotated")?;
    assert_eq!(store.load()?, b"mock-rotated");
    store.clear()?;
    assert!(store.load().is_err());
    println!("Private Secret Service save, rotate, load and clear passed");
    Ok(())
}
