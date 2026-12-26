//! Who's here, by their Jellyfin account: everyone may be rid of what they
//! asked for, and a Jellyfin administrator sees the admin pages. Sessions are
//! kept in a file, to outlast a restart: by the hash of their token, which
//! logs nobody in.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use collect::User;
use serde::{Deserialize, Serialize};
use topcoat::{
    Result,
    context::{Cx, context},
    router::{error::RouterErrorExt, href},
    session::{self, Session, TokenHash},
};

/// After this many wrong passwords within `WINDOW`, no more are tried.
const ATTEMPTS: usize = 10;
const WINDOW: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Default)]
pub struct Sessions {
    /// By the token's hash, in hex
    known: Arc<Mutex<HashMap<String, Known>>>,
    file: Option<PathBuf>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Known {
    expires: SystemTime,
    user: User,
}

fn key(hash: &TokenHash) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Sessions {
    /// Those from before, if they were kept.
    pub fn load(directory: Option<PathBuf>) -> Self {
        let file = directory.map(|dir| dir.join("sessions.json"));
        let text = file.as_ref().and_then(|file| std::fs::read(file).ok());
        // One that can't be read only means logging in again
        let known = text
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Self {
            known: Arc::new(Mutex::new(known)),
            file,
        }
    }

    fn change(&self, change: impl FnOnce(&mut HashMap<String, Known>)) {
        let mut known = self.known.lock().unwrap();
        change(&mut known);
        let now = SystemTime::now();
        known.retain(|_, k| k.expires > now);
        if let Some(file) = &self.file
            && let Err(error) = collect::write_whole(file, &*known)
        {
            eprintln!("status: {}: {error}", file.display());
        }
    }

    fn add(&self, session: Session, user: User) {
        let expires = session.expires_at;
        self.change(|known| {
            known.insert(key(&session.token_hash), Known { expires, user });
        });
    }

    fn get(&self, hash: &TokenHash) -> Option<User> {
        let known = self.known.lock().unwrap();
        let session = known.get(&key(hash))?;
        (session.expires > SystemTime::now()).then(|| session.user.clone())
    }
}

#[derive(Clone, Default)]
pub struct Failures(Arc<Mutex<Vec<Instant>>>);

impl Failures {
    pub fn too_many(&self) -> bool {
        let mut failures = self.0.lock().unwrap();
        failures.retain(|at| at.elapsed() < WINDOW);
        failures.len() >= ATTEMPTS
    }

    pub fn add(&self) {
        self.0.lock().unwrap().push(Instant::now());
    }
}

pub async fn user(cx: &Cx) -> Result<Option<User>> {
    let hash = session::token_hash(cx).await?;
    Ok(hash.and_then(|hash| context::<Sessions>(cx).get(&hash)))
}

pub async fn is_admin(cx: &Cx) -> Result<bool> {
    Ok(user(cx).await?.is_some_and(|user| user.admin))
}

/// For what needs to know who it is: anyone else goes to the login.
pub async fn require_user(cx: &Cx) -> Result<User> {
    let user = user(cx).await?;
    Ok(user.ok_or_redirect(href!(crate::app::login::login).resolve(cx))?)
}

/// For every admin page, first: anyone else goes to the login.
pub async fn require_admin(cx: &Cx) -> Result<User> {
    let admin = user(cx).await?.filter(|user| user.admin);
    Ok(admin.ok_or_redirect(href!(crate::app::login::login).resolve(cx))?)
}

pub async fn log_in(cx: &Cx, user: User) -> Result<()> {
    let session = session::start(cx).await?;
    context::<Sessions>(cx).add(session, user);
    Ok(())
}

pub async fn log_out(cx: &Cx) -> Result<()> {
    if let Some(hash) = session::stop(cx).await? {
        context::<Sessions>(cx).change(|known| {
            known.remove(&key(&hash));
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_outlast_a_restart() {
        let directory = std::env::temp_dir().join(format!("status-sessions-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let hash = |byte| TokenHash::new([byte; 32]);
        let session = |byte, expires_at| Session {
            token_hash: hash(byte),
            expires_at,
        };
        let user = User {
            id: "abc".into(),
            name: "Ada".into(),
            admin: false,
        };
        let soon = SystemTime::now() + Duration::from_secs(60);
        let load = || Sessions::load(Some(directory.clone()));
        load().add(session(1, soon), user.clone());
        load().add(session(2, SystemTime::now()), user.clone());
        assert_eq!(load().get(&hash(1)), Some(user));
        assert_eq!(load().get(&hash(2)), None);
        assert_eq!(load().get(&hash(3)), None);
        load().change(|known| known.clear());
        assert_eq!(load().get(&hash(1)), None);

        std::fs::write(directory.join("sessions.json"), "{").unwrap();
        assert_eq!(load().get(&hash(1)), None);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
