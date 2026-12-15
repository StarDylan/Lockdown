//! Each person's contact methods and notification rules (notifications.md).

use crate::model::{Condition, IfUnknown, Level, MethodKind, Urgency};
use crate::time::Millis;
use anyhow::Result;
use serde::Serialize;
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct ContactMethod {
    pub id: i64,
    pub person_id: i64,
    pub kind: String,
    pub name: String,
    pub address: String,
    pub created_at: Millis,
    pub last_used_at: Option<Millis>,
}

impl ContactMethod {
    pub fn kind(&self) -> MethodKind {
        MethodKind::parse(&self.kind).unwrap_or(MethodKind::Notify)
    }
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Rule {
    pub id: i64,
    pub person_id: i64,
    pub urgency: String,
    pub delay_min: i64,
    pub contact_method_id: Option<i64>,
    pub method_name: Option<String>,
    pub kind: String,
    pub style: String,
    pub repeat_min: i64,
    pub conditions: String,
    pub if_unknown: String,
    pub created_at: Millis,
}

impl Rule {
    pub fn kind(&self) -> MethodKind {
        MethodKind::parse(&self.kind).unwrap_or(MethodKind::Notify)
    }
    /// The list it's in: an urgency, or Resolved (the column keeps its
    /// old name, `urgency`).
    pub fn level(&self) -> Level {
        Level::parse(&self.urgency).unwrap_or(Level::Urgent)
    }
    pub fn conditions(&self) -> Vec<Condition> {
        Condition::parse_list(&self.conditions)
    }
    pub fn if_unknown(&self) -> IfUnknown {
        IfUnknown::parse(&self.if_unknown)
    }
    /// "Mac · CODE RED takeover", or "Every phone · critical push".
    pub fn method_label(&self) -> String {
        let who = match &self.method_name {
            Some(n) => n.as_str(),
            None => self.kind().every(),
        };
        match self.kind() {
            MethodKind::Notify | MethodKind::Script => who.to_string(),
            k => format!("{who} · {}", k.style_label(&self.style)),
        }
    }
    /// "immediately", "after 2 minutes".
    pub fn when(&self) -> String {
        match self.delay_min {
            0 => "Immediately".into(),
            1 => "After 1 minute".into(),
            n => format!("After {n} minutes"),
        }
    }
    /// "Emergency incidents, immediately, only if home", for the timeline.
    pub fn summary(&self) -> String {
        let mut s = match self.level() {
            Level::Resolved => "Resolved incidents".to_string(),
            l => format!("{} incidents, {}", l.label(), self.when().to_lowercase()),
        };
        if self.repeat_min > 0 {
            s += &format!(", every {} min until acknowledged", self.repeat_min);
        }
        let cs: Vec<&str> = self.conditions().iter().map(|c| c.phrase()).collect();
        if !cs.is_empty() {
            s += &format!(", only if {}", cs.join(" and "));
            if self.if_unknown() == IfUnknown::Wait {
                s += " (waiting if unknown)";
            }
        }
        s
    }
}

/// What the rule form saves.
#[derive(Debug, Clone)]
pub struct RuleFields {
    pub level: Level,
    pub delay_min: i64,
    pub contact_method_id: Option<i64>,
    pub kind: MethodKind,
    pub style: String,
    pub repeat_min: i64,
    pub conditions: Vec<Condition>,
    pub if_unknown: IfUnknown,
}

const METHOD_COLS: &str = "id, person_id, kind, name, address, created_at, last_used_at";

pub async fn contact_methods<'e>(
    db: impl SqliteExecutor<'e>,
    person: i64,
) -> Result<Vec<ContactMethod>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {METHOD_COLS} FROM contact_methods WHERE person_id = ? ORDER BY kind, name"
    ))
    .bind(person)
    .fetch_all(db)
    .await?)
}

pub async fn contact_method<'e>(
    db: impl SqliteExecutor<'e>,
    id: i64,
) -> Result<Option<ContactMethod>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {METHOD_COLS} FROM contact_methods WHERE id = ?"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?)
}

pub async fn create_contact_method(
    pool: &SqlitePool,
    person: i64,
    kind: MethodKind,
    name: &str,
    address: &str,
    now: Millis,
) -> Result<i64> {
    Ok(sqlx::query(
        "INSERT INTO contact_methods (person_id, kind, name, address, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(person)
    .bind(kind.as_str())
    .bind(name)
    .bind(address)
    .bind(now)
    .execute(pool)
    .await?
    .last_insert_rowid())
}

/// Deletes a contact method and the rules that named it.
pub async fn delete_contact_method(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM contact_methods WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

const RULE_SELECT: &str = "SELECT r.id, r.person_id, r.urgency, r.delay_min, r.contact_method_id,
    m.name AS method_name, r.kind, r.style, r.repeat_min, r.conditions, r.if_unknown, r.created_at
  FROM notification_rules r LEFT JOIN contact_methods m ON m.id = r.contact_method_id";

/// A person's rules, for one list or all, in the order they fire.
pub async fn rules<'e>(
    db: impl SqliteExecutor<'e>,
    person: i64,
    level: Option<Level>,
) -> Result<Vec<Rule>> {
    Ok(sqlx::query_as(&format!(
        "{RULE_SELECT} WHERE r.person_id = ?1 AND (?2 IS NULL OR r.urgency = ?2)
         ORDER BY r.urgency, r.delay_min, r.id"
    ))
    .bind(person)
    .bind(level.map(|l| l.as_str()))
    .fetch_all(db)
    .await?)
}

pub async fn rule<'e>(db: impl SqliteExecutor<'e>, id: i64) -> Result<Option<Rule>> {
    Ok(sqlx::query_as(&format!("{RULE_SELECT} WHERE r.id = ?"))
        .bind(id)
        .fetch_optional(db)
        .await?)
}

pub async fn create_rule<'e>(
    db: impl SqliteExecutor<'e>,
    person: i64,
    f: &RuleFields,
    now: Millis,
) -> Result<i64> {
    Ok(sqlx::query(
        "INSERT INTO notification_rules (person_id, urgency, delay_min, contact_method_id, kind,
           style, repeat_min, conditions, if_unknown, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(person)
    .bind(f.level.as_str())
    .bind(f.delay_min)
    .bind(f.contact_method_id)
    .bind(f.kind.as_str())
    .bind(&f.style)
    .bind(f.repeat_min)
    .bind(Condition::format_list(&f.conditions))
    .bind(f.if_unknown.as_str())
    .bind(now)
    .execute(db)
    .await?
    .last_insert_rowid())
}

pub async fn update_rule(pool: &SqlitePool, id: i64, f: &RuleFields) -> Result<()> {
    sqlx::query(
        "UPDATE notification_rules SET urgency = ?, delay_min = ?, contact_method_id = ?, kind = ?,
           style = ?, repeat_min = ?, conditions = ?, if_unknown = ? WHERE id = ?",
    )
    .bind(f.level.as_str())
    .bind(f.delay_min)
    .bind(f.contact_method_id)
    .bind(f.kind.as_str())
    .bind(&f.style)
    .bind(f.repeat_min)
    .bind(Condition::format_list(&f.conditions))
    .bind(f.if_unknown.as_str())
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_rule(pool: &SqlitePool, id: i64) -> Result<()> {
    sqlx::query("DELETE FROM notification_rules WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// The rules a new person starts with (notifications.md): Emergency is
/// every desktop as a takeover and every phone as a critical push; Urgent a
/// popup and a time-sensitive push; Can wait and Resolved every desktop as
/// a banner, plus a quiet push when they're not at a computer.
pub fn default_rules() -> Vec<RuleFields> {
    let r = |level: Urgency, kind, style: &str, conditions: &str| RuleFields {
        level: level.into(),
        delay_min: 0,
        contact_method_id: None,
        kind,
        style: style.into(),
        repeat_min: 0,
        conditions: Condition::parse_list(conditions),
        if_unknown: IfUnknown::Notify,
    };
    vec![
        r(Urgency::Emergency, MethodKind::Desktop, "takeover", ""),
        r(Urgency::Emergency, MethodKind::Push, "critical", ""),
        r(Urgency::Urgent, MethodKind::Desktop, "popup", ""),
        r(
            Urgency::Urgent,
            MethodKind::Push,
            "time_sensitive",
            "!at_computer",
        ),
        r(Urgency::Low, MethodKind::Desktop, "banner", ""),
        r(Urgency::Low, MethodKind::Push, "quiet", "!at_computer"),
        RuleFields {
            level: Level::Resolved,
            ..r(Urgency::Low, MethodKind::Desktop, "banner", "")
        },
        RuleFields {
            level: Level::Resolved,
            ..r(Urgency::Low, MethodKind::Push, "quiet", "!at_computer")
        },
    ]
}
