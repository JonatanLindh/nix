//! Who may see the admin pages: whoever has a Jellyfin administrator's name
//! and password. Sessions are kept in memory: a restart logs everyone out.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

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
pub struct Sessions(Arc<Mutex<HashMap<TokenHash, SystemTime>>>);

impl Sessions {
    fn add(&self, session: Session) {
        let mut sessions = self.0.lock().unwrap();
        let now = SystemTime::now();
        sessions.retain(|_, expires| *expires > now);
        sessions.insert(session.token_hash, session.expires_at);
    }

    fn has(&self, hash: &TokenHash) -> bool {
        let sessions = self.0.lock().unwrap();
        sessions.get(hash).is_some_and(|expires| *expires > SystemTime::now())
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

pub async fn is_admin(cx: &Cx) -> Result<bool> {
    let hash = session::token_hash(cx).await?;
    Ok(hash.is_some_and(|hash| context::<Sessions>(cx).has(&hash)))
}

/// For every admin page, first: anyone else goes to the login.
pub async fn require_admin(cx: &Cx) -> Result<()> {
    let admin = is_admin(cx).await?.then_some(());
    Ok(admin.ok_or_redirect(href!(crate::app::login::login).resolve(cx))?)
}

pub async fn log_in(cx: &Cx) -> Result<()> {
    let session = session::start(cx).await?;
    context::<Sessions>(cx).add(session);
    Ok(())
}

pub async fn log_out(cx: &Cx) -> Result<()> {
    if let Some(hash) = session::stop(cx).await? {
        context::<Sessions>(cx).0.lock().unwrap().remove(&hash);
    }
    Ok(())
}
