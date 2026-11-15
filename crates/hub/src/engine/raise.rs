//! One request to raise or end an alarm from outside Grafana, the same
//! whether it arrives through the API (D61) or over MQTT (D62).

use super::api_alarms::Source;
use super::*;

/// The JSON body of `POST /api/v1/alarms`, and the payload on
/// `lockdown/alarms/raise`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RaiseRequest {
    pub title: String,
    /// Not needed when resolving by key.
    #[serde(default)]
    pub level: Option<String>,
    pub policy: Option<String>,
    pub person: Option<String>,
    pub backup: Option<String>,
    /// `condition` (default) or `event`.
    pub kind: Option<String>,
    pub depends: Option<String>,
    pub description: Option<String>,
    pub key: Option<String>,
    /// With `key`: the problem is over.
    #[serde(default)]
    pub resolved: bool,
}

/// Why a request was refused.
#[derive(Debug)]
pub enum RaiseError {
    /// The request doesn't make sense (400).
    Bad(String),
    /// Nothing to resolve with that title and key (404).
    NotFound(String),
    Other(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for RaiseError {
    fn from(e: E) -> Self {
        RaiseError::Other(e.into())
    }
}

impl std::fmt::Display for RaiseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RaiseError::Bad(m) | RaiseError::NotFound(m) => f.write_str(m),
            RaiseError::Other(e) => write!(f, "{e:#}"),
        }
    }
}

/// What a request did: the alarm, and whether it was newly raised.
pub struct Raised {
    pub id: i64,
    pub created: bool,
}

fn bad(msg: impl Into<String>) -> RaiseError {
    RaiseError::Bad(msg.into())
}

fn trimmed(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

impl Engine {
    /// Raises an alarm, or ends one when the request says `resolved`.
    ///
    /// The API is strict: an unknown level, policy or person is refused,
    /// because a script gets the answer and can be fixed. MQTT has nobody
    /// to answer, so a request with a title always raises an alarm: an
    /// unknown level or policy falls back to the default and the alarm's
    /// timeline says so, rather than a real problem being dropped.
    pub async fn raise_request(
        &self,
        r: RaiseRequest,
        source: Source,
        by: &Actor,
    ) -> Result<Raised, RaiseError> {
        let strict = source == Source::Api;
        let title = r.title.trim().to_string();
        if title.is_empty() || title.chars().count() > 200 {
            return Err(bad("title must be 1 to 200 characters"));
        }
        let key = trimmed(r.key);
        if key.as_ref().is_some_and(|k| k.chars().count() > 100) {
            return Err(bad("key must be at most 100 characters"));
        }

        if r.resolved {
            let key =
                key.ok_or_else(|| bad("resolving by title needs the key it was raised with"))?;
            let a = self
                .api_alarm_by_key(source, &title, &key)
                .await?
                .ok_or_else(|| {
                    RaiseError::NotFound("no alarm going with that title and key".into())
                })?;
            self.source_ended(a.id, by).await?;
            return Ok(Raised {
                id: a.id,
                created: false,
            });
        }

        let level = match trimmed(r.level).map(|l| l.parse::<Level>()) {
            Some(Ok(l)) => Some(l),
            Some(Err(e)) if strict => return Err(bad(e.to_string())),
            None if strict => return Err(bad("level is needed: e, p-high, p-medium or p-low")),
            _ => None,
        };
        let event = match r.kind.as_deref().map(str::trim) {
            None | Some("" | "condition") => false,
            Some("event") => true,
            Some(k) if strict => return Err(bad(format!("no kind {k:?}: use condition or event"))),
            Some(_) => false,
        };
        let (policy, person, backup) = (trimmed(r.policy), trimmed(r.person), trimmed(r.backup));
        if strict {
            if let Some(p) = &policy {
                if db::policy(&self.db, p).await?.is_none() {
                    return Err(bad(format!("no escalation policy {p:?}")));
                }
            }
            for p in [&person, &backup].into_iter().flatten() {
                if db::person(&self.db, p).await?.is_none() {
                    return Err(bad(format!("no person {p:?}")));
                }
            }
        }
        let (id, created) = self
            .raise(
                ApiAlarm {
                    source,
                    title,
                    level,
                    policy,
                    person,
                    backup,
                    event,
                    depends: trimmed(r.depends),
                    description: trimmed(r.description),
                    key,
                },
                by,
            )
            .await?;
        Ok(Raised { id, created })
    }
}
