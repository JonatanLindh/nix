//! Who's here, by their Jellyfin account: everyone may be rid of what they
//! asked for, and a Jellyfin administrator sees the admin pages. Sessions are
//! kept in memory: a restart logs everyone out.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use collect::User;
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
pub struct Sessions(Arc<Mutex<HashMap<TokenHash, (SystemTime, User)>>>);

impl Sessions {
    fn add(&self, session: Session, user: User) {
        let mut sessions = self.0.lock().unwrap();
        let now = SystemTime::now();
        sessions.retain(|_, (expires, _)| *expires > now);
        sessions.insert(session.token_hash, (session.expires_at, user));
    }

    fn get(&self, hash: &TokenHash) -> Option<User> {
        let sessions = self.0.lock().unwrap();
        let (expires, user) = sessions.get(hash)?;
        (*expires > SystemTime::now()).then(|| user.clone())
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
pub async fn require_admin(cx: &Cx) -> Result<()> {
    let admin = is_admin(cx).await?.then_some(());
    Ok(admin.ok_or_redirect(href!(crate::app::login::login).resolve(cx))?)
}

pub async fn log_in(cx: &Cx, user: User) -> Result<()> {
    let session = session::start(cx).await?;
    context::<Sessions>(cx).add(session, user);
    Ok(())
}

pub async fn log_out(cx: &Cx) -> Result<()> {
    if let Some(hash) = session::stop(cx).await? {
        context::<Sessions>(cx).0.lock().unwrap().remove(&hash);
    }
    Ok(())
}
