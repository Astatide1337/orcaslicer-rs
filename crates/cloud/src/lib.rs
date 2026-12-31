//! Open-source Orca preset sync and encrypted session persistence.
#![forbid(unsafe_code)]

mod auth;
pub mod desktop_sync;
pub mod migration;
mod profiles;
mod release;
pub use profiles::{ApplyReport, ProfileFolder, apply_profiles};
pub use release::{ReleaseOffer, ReleaseQuery, check_release, select_release};
#[cfg(target_os = "macos")]
mod macos_keychain;
#[cfg(target_os = "linux")]
mod secret_service;
mod secrets;
mod sync;
mod updater;
#[cfg(windows)]
mod windows_credentials;
pub use updater::{StagedVendor, VendorOffer, VendorUpdater};
#[cfg(windows)]
pub use windows_credentials::WindowsCredentialLocker;

pub use auth::{BrowserLogin, LOGIN_COMPLETE, LOGIN_FAILED, OAuth, Session, SessionStore};
#[cfg(target_os = "macos")]
pub use macos_keychain::MacKeychain;
#[cfg(target_os = "linux")]
pub use secret_service::SecretService;
pub use secrets::TokenFile;
pub use sync::{Cloud, CloudError, CreatedProfile, Profile, Pull, Push, profile_id};

/// Resource compatibility gate from PresetUpdater.cpp. Versions must belong
/// to the same major/minor series and, for plugins, the same patch century.
pub fn resource_update_available(current: &semver::Version, offered: &semver::Version, check_patch: bool) -> bool {
    current.major == offered.major
        && current.minor == offered.minor
        && (!check_patch || current.patch / 100 == offered.patch / 100)
        && current < offered
}
