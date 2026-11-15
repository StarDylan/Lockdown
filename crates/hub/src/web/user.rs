//! The signed-in person, and what every page's frame needs from them.

use super::{auth, code_red, cookie, forbidden, AppState, WebError, WebResult};
use crate::db::{self, PersonRow};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::Method;
use std::sync::Arc;

/// The signed-in person. Pages that take this redirect to sign-in if
/// there's no valid session.
pub struct User {
    pub person: PersonRow,
    pub code_red: Vec<code_red::CodeRed>,
    /// Why alarms can't reach phones right now, if they can't.
    pub trouble: Option<&'static str>,
}

impl User {
    pub fn is_admin(&self) -> bool {
        self.person.is_admin()
    }
    pub fn require_admin(&self) -> WebResult<()> {
        if self.is_admin() {
            Ok(())
        } else {
            Err(forbidden())
        }
    }
    pub fn page(&self, nav: &'static str, title: impl Into<String>) -> Layout {
        Layout {
            title: title.into(),
            nav,
            user_name: self.person.name.clone(),
            user_id: self.person.id.clone(),
            is_admin: self.is_admin(),
            live: false,
            code_red: self.code_red.clone(),
            trouble: self.trouble,
        }
    }
}

impl FromRequestParts<Arc<AppState>> for User {
    type Rejection = WebError;

    async fn from_request_parts(
        parts: &mut Parts,
        s: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let next = parts
            .uri
            .path_and_query()
            .map(|p| p.as_str().to_string())
            .unwrap_or_else(|| "/".into());
        let next = if parts.method == Method::GET {
            next
        } else {
            "/".into()
        };
        let Some(token) = cookie(&parts.headers, auth::SESSION_COOKIE) else {
            return Err(WebError::SignIn(next));
        };
        let now = s.engine.clock.now();
        let Some(id) = db::session_person(&s.engine.db, &token, now).await? else {
            return Err(WebError::SignIn(next));
        };
        let Some(person) = db::person(&s.engine.db, &id).await? else {
            return Err(WebError::SignIn(next));
        };
        let code_red = code_red::load(&s.engine, &person.id).await?;
        let trouble = if s.ha.connected.load(std::sync::atomic::Ordering::SeqCst) {
            None
        } else if s.ha.configured.load(std::sync::atomic::Ordering::SeqCst) {
            Some("Home Assistant isn't connected, so alarms can't reach phones right now.")
        } else {
            Some("Home Assistant isn't set up, so alarms can't reach phones.")
        };
        Ok(User {
            person,
            code_red,
            trouble,
        })
    }
}

/// What every page's frame needs.
pub struct Layout {
    pub title: String,
    pub nav: &'static str,
    pub user_name: String,
    pub user_id: String,
    pub is_admin: bool,
    /// Reload when alarms change.
    pub live: bool,
    pub code_red: Vec<code_red::CodeRed>,
    /// Shown on every page while phones can't be reached.
    pub trouble: Option<&'static str>,
}

impl Layout {
    /// Someone signed in hasn't acknowledged a CODE RED yet: the full takeover.
    pub fn code_red_loud(&self) -> bool {
        self.code_red.iter().any(|r| !r.acked)
    }
    pub fn code_red_drill(&self) -> bool {
        self.code_red.iter().all(|r| r.drill)
    }
    pub fn live(mut self) -> Self {
        self.live = true;
        self
    }
}
