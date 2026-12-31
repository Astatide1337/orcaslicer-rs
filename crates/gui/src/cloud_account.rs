//! Native account controls for WebUserLoginDialog.cpp and GUI_App.cpp.
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant, SystemTime},
};

use crate::controls::Modal;
use eframe::egui::*;
use orca_cloud::{
    Cloud, CloudError, OAuth, Session, SessionStore, TokenFile,
    desktop_sync::{self, Conflict, DeleteQueue, Pass},
    migration,
};

use crate::App;

type Store = Box<dyn SessionStore + Send>;
type Identity = (String, String);

struct Config {
    data: PathBuf,
    api: String,
    auth: String,
    key: String,
    encrypted: bool,
    browser_text: std::collections::BTreeMap<&'static str, String>,
}

impl Config {
    fn oauth(&self) -> Result<OAuth<Store>, CloudError> {
        let store: Store = if self.encrypted {
            let system = |command: &str, args: &[&str]| {
                std::process::Command::new(command)
                    .args(args)
                    .output()
                    .ok()
                    .filter(|result| result.status.success())
                    .and_then(|result| String::from_utf8(result.stdout).ok())
                    .map(|value| value.trim().to_owned())
            };
            let machine = std::fs::read_to_string("/etc/machine-id")
                .ok()
                .filter(|value| !value.trim().is_empty())
                .or_else(|| system("hostname", &[]))
                .ok_or(CloudError::SessionStorage)?;
            let user =
                system("id", &["-un"]).or_else(|| std::env::var("USERNAME").ok()).ok_or(CloudError::SessionStorage)?;
            Box::new(
                TokenFile::new(self.data.join("orca_refresh_token.sec"), machine.trim(), &user)
                    .map_err(|_| CloudError::SessionStorage)?,
            )
        } else {
            #[cfg(target_os = "linux")]
            let keychain = orca_cloud::SecretService;
            #[cfg(target_os = "macos")]
            let keychain = orca_cloud::MacKeychain;
            #[cfg(windows)]
            let keychain = orca_cloud::WindowsCredentialLocker;
            #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
            let keychain = return Err(CloudError::SessionStorage);
            Box::new(keychain)
        };
        Ok(OAuth::new(&self.auth, self.key.clone(), store)?.with_profile_directory(&self.data))
    }
}

enum Event {
    Browser(url::Url),
    Auth(Option<Identity>, Result<Session, CloudError>),
    SignedOut(Result<(), CloudError>),
    /// Whether the account has no presets yet.
    Empty(Result<bool, CloudError>),
    Sync(DeleteQueue, orca_presets::Result<Pass>),
    Forced(orca_presets::Result<Option<Conflict>>),
    Remote(orca_presets::Result<Conflict>),
}

#[derive(Default)]
pub(super) struct Account {
    session: Option<Session>,
    identity: Option<Identity>,
    events: Option<Receiver<Event>>,
    cancel: Option<Arc<AtomicBool>>,
    started: bool,
    login: bool,
    logout: bool,
    failure: bool,
    refresh_at: Option<Instant>,
    sync_at: Option<Instant>,
    pulled: bool,
    manual: bool,
    deletes: DeleteQueue,
    pass: Option<Pass>,
    /// A new sign-in, before its account is asked for presets.
    joined: bool,
    migrate: Option<PathBuf>,
    conflicts: std::collections::VecDeque<Conflict>,
    too_large: Option<String>,
    warned_size: bool,
    confirm_force: bool,
}

impl Account {
    fn run(&mut self, ctx: &Context, work: impl FnOnce(Sender<Event>, Context) + Send + 'static) {
        let (send, recv) = mpsc::channel();
        self.events = Some(recv);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            work(send, ctx.clone());
            ctx.request_repaint();
        });
    }

    fn authenticate(&mut self, ctx: &Context, config: Config, provider: Option<&'static str>) {
        let cancel = Arc::new(AtomicBool::new(false));
        if provider.is_some() {
            self.cancel = Some(cancel.clone());
        }
        self.run(ctx, move |send, ctx| {
            let mut identity = None;
            let result = (|| {
                let mut oauth = config.oauth()?;
                let Some(provider) = provider else {
                    identity = oauth.stored_user();
                    return oauth.refresh();
                };
                let port = std::env::var("ORCA_LOOPBACK_PORT").ok().and_then(|value| value.parse().ok());
                let login = oauth.begin_browser_login(provider, port)?;
                send.send(Event::Browser(login.authorization_url.clone())).map_err(|_| CloudError::Callback)?;
                ctx.request_repaint();
                login.finish_translated(
                    &mut oauth,
                    Duration::from_secs(180),
                    || cancel.load(Ordering::Relaxed),
                    |key| config.browser_text.get(key).cloned().unwrap_or_else(|| key.into()),
                )
            })();
            let _ = send.send(Event::Auth(identity, result));
        });
    }
}

impl App {
    fn cloud_config(&self) -> Option<Config> {
        let setting = |key: &str, fallback: &str| {
            let value = self.desktop.text(key);
            if value.is_empty() { fallback.into() } else { value.into() }
        };
        Some(Config {
            data: self.settings.profiles.data.clone()?,
            api: setting("orca_api_url", "https://api.orcaslicer.com"),
            auth: setting("orca_auth_url", "https://auth.orcaslicer.com"),
            key: setting("orca_pub_key", "sb_publishable_lvVe_whOi80SU9BPSxM1kA_tbt9AbR_"),
            encrypted: self.desktop.flag("use_encrypted_token_file"),
            browser_text: orca_cloud::LOGIN_COMPLETE
                .into_iter()
                .chain(orca_cloud::LOGIN_FAILED)
                .map(|key| (key, self.tr(key)))
                .collect(),
        })
    }

    fn cloud_folder(&mut self, data: &Path, account: &str) -> orca_presets::Result<()> {
        if (!account.is_empty() && Path::new(account).file_name() != Some(account.as_ref()))
            || account.contains(['/', '\\', ':'])
        {
            return Err("Invalid account preset directory".into());
        }
        if self.desktop.text("preset_folder") != account {
            self.desktop.config.settings["app"]["preset_folder"] = account.into();
            self.desktop.dirty = true;
            self.reload_installed_presets(data)?;
        }
        Ok(())
    }

    fn cloud_event(&mut self, ctx: &Context, config: &Config, event: Event) {
        let now = Instant::now();
        let local_only = self.desktop.flag("stealth_mode");
        match event {
            Event::Browser(url) => {
                if !local_only {
                    ctx.open_url(OpenUrl::new_tab(url.as_str()));
                }
            }
            Event::Auth(stored, result) => {
                let login = self.cloud_account.cancel.take();
                match result {
                    Ok(session) => {
                        self.cloud_account.refresh_at = Some(
                            now + session
                                .refresh_after(SystemTime::now())
                                .unwrap_or(Duration::from_secs(900))
                                .max(Duration::from_secs(1)),
                        );
                        let nickname =
                            if session.nickname().is_empty() { session.username() } else { session.nickname() };
                        self.cloud_account.identity = Some((session.user_id().into(), nickname.into()));
                        self.cloud_account.session = Some(session);
                        self.cloud_account.joined |= login.is_some();
                        if !self.cloud_account.pulled {
                            self.cloud_account.sync_at = Some(now);
                        }
                    }
                    Err(error) => {
                        self.desktop.log(&error.to_string());
                        if login.is_some_and(|cancel| !cancel.load(Ordering::Relaxed)) {
                            self.cloud_account.failure = true;
                        } else if let Some(stored) = stored {
                            self.cloud_account.identity = Some(stored);
                            self.cloud_account.refresh_at = Some(now + Duration::from_secs(60));
                        } else if self.cloud_account.session.is_none() {
                            self.cloud_account.refresh_at = None;
                        }
                    }
                }
            }
            Event::SignedOut(result) => {
                if let Err(error) = result {
                    self.desktop.log(&error.to_string());
                }
                self.cloud_account.identity = None;
                self.cloud_account.pulled = false;
                self.cloud_account.pass = None;
                self.cloud_account.joined = false;
                self.cloud_account.migrate = None;
                self.cloud_account.conflicts.clear();
                self.cloud_account.refresh_at = None;
                self.cloud_account.sync_at = None;
                self.cloud_account.deletes = DeleteQueue::default();
                if let Err(error) = self.cloud_folder(&config.data, "") {
                    self.desktop.log(&error.to_string());
                }
            }
            Event::Empty(Ok(true)) if !local_only => {
                self.cloud_account.migrate = self
                    .cloud_account
                    .identity
                    .as_ref()
                    .and_then(|(account, _)| migration::source(&config.data.join("user"), account));
            }
            Event::Empty(Err(error)) => self.desktop.log(&error.to_string()),
            Event::Empty(_) => {}
            Event::Sync(queue, result) => {
                self.cloud_account.deletes = queue;
                match result {
                    Ok(pass) if !local_only => self.cloud_account.pass = Some(pass),
                    Err(error) => {
                        if matches!(error.downcast_ref::<CloudError>(), Some(CloudError::Http(401))) {
                            self.cloud_account.refresh_at = Some(now);
                        }
                        self.desktop.log(&error.to_string());
                    }
                    _ => {}
                }
            }
            Event::Remote(result) => match result {
                Ok(conflict) if !local_only && !self.edited_presets() => {
                    if let Some((account, _)) = &self.cloud_account.identity
                        && let Some(bundle) = &mut self.settings.bundle
                    {
                        let update = conflict
                            .accept_remote(bundle, &self.settings.profiles.user, account)
                            .and_then(|()| self.reload_installed_presets(&config.data));
                        if let Err(error) = update {
                            self.desktop.log(&error.to_string());
                        } else {
                            self.cloud_account.conflicts.pop_front();
                        }
                    }
                }
                Err(error) => self.desktop.log(&error.to_string()),
                _ => {}
            },
            Event::Forced(result) => match result {
                Ok(Some(conflict)) => self.cloud_account.conflicts.push_front(conflict),
                Ok(None) => {
                    self.cloud_account.sync_at = Some(now);
                    if !self.edited_presets()
                        && let Err(error) = self.reload_installed_presets(&config.data)
                    {
                        self.desktop.log(&error.to_string());
                    }
                }
                Err(error) => self.desktop.log(&error.to_string()),
            },
        }
    }

    pub(super) fn cloud_tick(&mut self, ctx: &Context) {
        let Some(config) = self.cloud_config() else { return };
        let event = self.cloud_account.events.as_ref().map(Receiver::try_recv);
        match event {
            Some(Ok(event)) => {
                if !matches!(event, Event::Browser(_)) {
                    self.cloud_account.events = None;
                }
                self.cloud_event(ctx, &config, event);
            }
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.cloud_account.events = None;
                self.cloud_account.cancel = None;
            }
            Some(Err(mpsc::TryRecvError::Empty)) | None => {}
        }
        if self.desktop.flag("stealth_mode") {
            if let Some(cancel) = &self.cloud_account.cancel {
                cancel.store(true, Ordering::Relaxed);
            }
            return;
        }
        if self.cloud_account.events.is_some() || self.settings.profiles.wizard.is_some() {
            return;
        }
        let now = Instant::now();
        if !self.cloud_account.started || self.cloud_account.refresh_at.is_some_and(|deadline| deadline <= now) {
            self.cloud_account.started = true;
            self.cloud_account.refresh_at = Some(now + Duration::from_secs(60));
            self.cloud_account.authenticate(ctx, config, None);
            return;
        }
        if self.cloud_account.migrate.is_some() {
            return;
        }
        if self.cloud_account.joined
            && let Some(session) = &self.cloud_account.session
        {
            let token = session.access_token().to_owned();
            self.cloud_account.joined = false;
            self.cloud_account.run(ctx, move |send, _| {
                let empty = || Ok(Cloud::new(&config.api)?.pull(&token, 0)?.upserts.is_empty());
                let result = match empty() {
                    // A new token can take a moment to be known everywhere.
                    Err(CloudError::Http(401)) => {
                        std::thread::sleep(Duration::from_secs(5));
                        empty()
                    }
                    result => result,
                };
                let _ = send.send(Event::Empty(result));
            });
            return;
        }
        if let Some((account, _)) = self.cloud_account.identity.clone()
            && !self.edited_presets()
        {
            if let Err(error) = self.cloud_folder(&config.data, &account) {
                self.desktop.log(&error.to_string());
                return;
            }
            let root = self.settings.profiles.user.clone();
            if let Some(pass) = self.cloud_account.pass.take()
                && let Some(bundle) = self.settings.bundle.as_mut()
            {
                let mut context = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
                match pass.apply(bundle, &root, &account, &mut context) {
                    Ok(report) => {
                        if let Err(error) = desktop_sync::save_sync_cursor(&root, pass.pull.next_cursor) {
                            self.desktop.log(&error.to_string());
                        }
                        self.cloud_account.sync_at = Some(
                            now + if self.cloud_account.pulled { Duration::from_secs(60) } else { Duration::ZERO },
                        );
                        self.cloud_account.pulled = true;
                        self.cloud_account.conflicts.extend(pass.conflicts);
                        if let Some(name) = pass.too_large.into_iter().next()
                            && !std::mem::replace(&mut self.cloud_account.warned_size, true)
                        {
                            self.cloud_account.too_large = Some(name);
                        }
                        if (report.saved + report.removed > 0 || pass.pushed)
                            && let Err(error) = self.reload_installed_presets(&config.data)
                        {
                            self.desktop.log(&error.to_string());
                        }
                    }
                    Err(error) => self.desktop.log(&error.to_string()),
                }
            }
            if (self.desktop.flag("sync_user_preset") || self.cloud_account.manual)
                && self.cloud_account.conflicts.is_empty()
                && self.cloud_account.sync_at.is_some_and(|deadline| deadline <= now)
                && let Some(session) = &self.cloud_account.session
                && let Some(bundle) = &self.settings.bundle
            {
                match desktop_sync::pending_drafts(bundle, &root, &account) {
                    Ok(drafts) => {
                        let token = session.access_token().to_owned();
                        let initial = !self.cloud_account.pulled && !self.cloud_account.manual;
                        self.cloud_account.manual = false;
                        let mut queue = std::mem::take(&mut self.cloud_account.deletes);
                        self.cloud_account.sync_at = Some(now + Duration::from_secs(60));
                        self.cloud_account.run(ctx, move |send, _| {
                            let result = (|| {
                                let service = Cloud::new(&config.api)?;
                                service.sync_pass(&token, &account, &root, drafts, &mut queue, initial)
                            })();
                            let _ = send.send(Event::Sync(queue, result));
                        });
                    }
                    Err(error) => {
                        self.desktop.log(&error.to_string());
                        self.cloud_account.sync_at = Some(now + Duration::from_secs(60));
                    }
                }
            }
        }
        for deadline in [self.cloud_account.refresh_at, self.cloud_account.sync_at].into_iter().flatten() {
            if deadline > now {
                ctx.request_repaint_after(deadline - now);
            }
        }
    }

    /// The name of the account while one is signed in.
    pub(super) fn cloud_name(&self) -> Option<String> {
        let (_, name) = self.cloud_account.identity.as_ref()?;
        Some(if name.is_empty() { self.tr("unknown name") } else { name.clone() })
    }
    pub(super) fn cloud_sync(&mut self, ctx: &Context) {
        self.cloud_account.sync_at = Some(Instant::now());
        self.cloud_account.manual = true;
        ctx.request_repaint();
    }
    /// Signs in, or offers what an account can do.
    pub(super) fn cloud_menu(&mut self, account: &Response) {
        if self.cloud_account.identity.is_none() {
            self.cloud_account.login |= account.clicked();
            return;
        }
        Popup::menu(account).show(|ui| {
            if ui.add_enabled(self.cloud_account.events.is_none(), Button::new(self.tr("Log Out"))).clicked() {
                self.cloud_account.logout = true;
            }
        });
    }

    pub(super) fn cloud_dialogs(&mut self, ctx: &Context) {
        if self.desktop.flag("stealth_mode") {
            return;
        }
        let Some(config) = self.cloud_config() else { return };
        if self.cloud_account.login || self.cloud_account.cancel.is_some() || self.cloud_account.failure {
            let response = Modal::new(Id::new("Orca Cloud login")).show(ctx, |ui| {
                crate::controls::title(ui, self.tr("Login"));
                if self.cloud_account.failure {
                    ui.label(self.tr("Login failed. Please try again."));
                }
                let mut provider = None;
                if self.cloud_account.cancel.is_some() {
                    ui.spinner();
                    ui.label(self.tr("Logging in"));
                } else {
                    ui.label(self.tr("Sign in to sync presets."));
                    ui.add_enabled_ui(self.cloud_account.events.is_none(), |ui| {
                        for (label, id) in [("Google", "google"), ("GitHub", "github")] {
                            if ui.button(label).clicked() {
                                provider = Some(id);
                            }
                        }
                    });
                }
                (provider, ui.button(self.tr("Cancel")).clicked())
            });
            if let Some(provider) = response.inner.0 {
                self.cloud_account.login = false;
                self.cloud_account.failure = false;
                self.cloud_account.authenticate(ctx, config, Some(provider));
            } else if response.inner.1 || response.should_close() {
                self.cloud_account.login = false;
                self.cloud_account.failure = false;
                if let Some(cancel) = &self.cloud_account.cancel {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        } else if self.cloud_account.logout {
            let response = Modal::new(Id::new("Orca Cloud logout")).show(ctx, |ui| {
                ui.label(self.tr("Are you sure to log out?"));
                crate::release_dialogs::confirmation_buttons(ui, &self.tr("Yes"), &self.tr("No"))
            });
            if response.inner == Some(true) && !self.edited_presets() && self.cloud_account.events.is_none() {
                let mut session = self.cloud_account.session.take();
                self.cloud_account.run(ctx, move |send, _| {
                    let result = config.oauth().and_then(|mut oauth| oauth.logout(&mut session, true));
                    let _ = send.send(Event::SignedOut(result));
                });
                self.cloud_account.logout = false;
            } else if response.inner.is_some() || response.should_close() {
                self.cloud_account.logout = false;
            }
        } else if let Some(source) = self.cloud_account.migrate.clone() {
            self.cloud_migration(ctx, &config, &source);
        } else if let Some(name) = &self.cloud_account.too_large {
            let response = Modal::new(Id::new("cloud preset size")).show(ctx, |ui| {
                ui.set_width(460.);
                crate::controls::title(ui, self.tr("Sync user presets"));
                ui.label(self.tr("The preset \"%s\" is too large to sync to the cloud (exceeds 1MB). Please reduce the preset size by removing custom configurations or use it locally only.").replace("%s", name));
                ui.button(self.tr("OK")).clicked()
            });
            if response.inner || response.should_close() {
                self.cloud_account.too_large = None;
            }
        } else if self.cloud_account.events.is_none()
            && let Some(conflict) = self.cloud_account.conflicts.front()
        {
            self.cloud_conflict(ctx, config, conflict.clone());
        }
    }

    fn cloud_migration(&mut self, ctx: &Context, config: &Config, source: &Path) {
        let name = source.file_name().unwrap_or_default();
        let place = if name == migration::DEFAULT {
            self.tr("your default profile")
        } else {
            self.tr("a user profile (folder: \"%s\")").replace("%s", &name.to_string_lossy())
        };
        let response = Modal::new(Id::new("cloud preset migration")).show(ctx, |ui| {
            ui.set_width(460.);
            crate::controls::title(ui, self.tr("Migrate User Presets"));
            ui.label(self.tr("Existing user presets were found in %s.\nDo you want to migrate them to your OrcaCloud profile?\nThis will copy your presets so they are available under your new account.").replace("%s", &place));
            crate::release_dialogs::confirmation_buttons(ui, &self.tr("Yes"), &self.tr("No"))
        });
        let Some(yes) = response.inner.or_else(|| response.should_close().then_some(false)) else { return };
        self.cloud_account.migrate = None;
        if yes
            && let Some((account, _)) = &self.cloud_account.identity
            && Path::new(account).file_name() == Some(account.as_ref())
            && let Err(error) = migration::copy(source, &config.data.join("user").join(account))
        {
            self.message = self.tr("Failed to migrate user presets:\n%s").replace("%s", &error.to_string());
        }
    }

    fn cloud_conflict(&mut self, ctx: &Context, config: Config, conflict: Conflict) {
        let name = &conflict.draft.name;
        let response = Modal::new(Id::new("cloud profile conflict")).show(ctx, |ui| {
            ui.set_width(460.);
            if self.cloud_account.confirm_force {
                crate::controls::title(ui, self.tr("Resolve cloud sync conflict"));
                ui.label(self.tr("Force push will overwrite the cloud copy of preset \"%s\" with your local changes.\nDo you want to continue?").replace("%s", name));
                return crate::release_dialogs::caution_buttons(ui, &self.tr("Yes"), &self.tr("No")).map(|yes| if yes { 3 } else { 4 });
            }
            crate::controls::title(ui, self.tr("Cloud sync conflict for preset \"%s\":").replace("%s", name));
            ui.label(match conflict.code {
                -1 => self.tr("This preset has a newer version in OrcaCloud.\nPull downloads the cloud copy. Force push overwrites it with your local preset."),
                -2 => self.tr("A preset with this name already exists in OrcaCloud.\nPull downloads the cloud copy. Force push overwrites it with your local preset."),
                -3 => self.tr("A preset with the same name was previously deleted from the cloud.\nDelete will delete your local preset. Force push overwrites it with your local preset."),
                _ => self.tr("There was an unexpected or unidentified preset conflict.\nPull downloads the cloud copy. Force push overwrites it with your local preset."),
            });
            crate::controls::answers(ui, |ui| {
                if crate::controls::main(ui, !self.edited_presets(), self.tr(if conflict.code == -3 { "Delete" } else { "Pull" })).clicked() {
                    Some(1)
                } else if crate::controls::other(ui, true, self.tr("Force push")).clicked() {
                    Some(2)
                } else if crate::controls::other(ui, true, self.tr("Cancel")).clicked() {
                    Some(0)
                } else {
                    None
                }
            })
        });
        match response.inner.or_else(|| response.should_close().then_some(0)) {
            Some(2) => self.cloud_account.confirm_force = true,
            Some(4) => self.cloud_account.confirm_force = false,
            Some(1) if self.cloud_account.events.is_none() => {
                if let Some(session) = &self.cloud_account.session {
                    let token = session.access_token().to_owned();
                    let mut conflict = conflict;
                    self.cloud_account.run(ctx, move |send, _| {
                        let result = Cloud::new(&config.api)
                            .map_err(Into::into)
                            .and_then(|cloud| conflict.fetch_remote(&cloud, &token))
                            .map(|()| conflict);
                        let _ = send.send(Event::Remote(result));
                    });
                }
            }
            Some(3) if self.cloud_account.events.is_none() => {
                if let Some(session) = &self.cloud_account.session {
                    let token = session.access_token().to_owned();
                    let account = session.user_id().to_owned();
                    self.cloud_account.run(ctx, move |send, _| {
                        let result = Cloud::new(&config.api)
                            .map_err(Into::into)
                            .and_then(|cloud| conflict.force(&cloud, &token, &account));
                        let _ = send.send(Event::Forced(result));
                    });
                    self.cloud_account.conflicts.pop_front();
                }
                self.cloud_account.confirm_force = false;
            }
            Some(0) => {
                self.cloud_account.confirm_force = false;
                self.cloud_account.conflicts.pop_front();
            }
            _ => {}
        }
    }
}
