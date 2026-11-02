//! Where people are: home/away and awake from Home Assistant, meetings
//! from the calendar, computer use from the agents.

use crate::routing::Presence;
use crate::time::Millis;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Home,
    Awake,
    InMeeting,
    MicActive,
}

impl Field {
    pub fn as_str(self) -> &'static str {
        match self {
            Field::Home => "home",
            Field::Awake => "awake",
            Field::InMeeting => "in_meeting",
            Field::MicActive => "mic_active",
        }
    }
    pub fn parse(s: &str) -> Option<Field> {
        [
            Field::Home,
            Field::Awake,
            Field::InMeeting,
            Field::MicActive,
        ]
        .into_iter()
        .find(|f| f.as_str() == s)
    }
}

type PresenceTuple = (
    String,
    Option<bool>,
    Option<bool>,
    Option<bool>,
    Option<bool>,
);

#[derive(Default)]
pub struct PresenceStore {
    current: RwLock<HashMap<String, Presence>>,
}

fn slot(p: &mut Presence, f: Field) -> &mut Option<bool> {
    match f {
        Field::Home => &mut p.home,
        Field::Awake => &mut p.awake,
        Field::InMeeting => &mut p.in_meeting,
        Field::MicActive => &mut p.mic_active,
    }
}

impl PresenceStore {
    pub async fn load(pool: &SqlitePool) -> Result<Self> {
        let rows: Vec<PresenceTuple> =
            sqlx::query_as("SELECT person_id, home, awake, in_meeting, mic_active FROM presence")
                .fetch_all(pool)
                .await?;
        let current = rows
            .into_iter()
            .map(|(id, home, awake, in_meeting, mic_active)| {
                (
                    id,
                    Presence {
                        home,
                        awake,
                        in_meeting,
                        mic_active,
                    },
                )
            })
            .collect();
        Ok(PresenceStore {
            current: RwLock::new(current),
        })
    }

    pub fn get(&self, person: &str) -> Presence {
        self.current
            .read()
            .unwrap()
            .get(person)
            .copied()
            .unwrap_or_default()
    }

    pub fn value(&self, person: &str, field: Field) -> Option<bool> {
        let mut p = self.get(person);
        *slot(&mut p, field)
    }

    /// Records a value. Returns true if it changed.
    pub async fn set(
        &self,
        pool: &SqlitePool,
        person: &str,
        field: Field,
        value: Option<bool>,
        now: Millis,
    ) -> Result<bool> {
        let updated = {
            let mut map = self.current.write().unwrap();
            let p = map.entry(person.to_string()).or_default();
            let s = slot(p, field);
            if *s == value {
                None
            } else {
                *s = value;
                Some(*p)
            }
        };
        let Some(p) = updated else {
            return Ok(false);
        };
        sqlx::query(
            "INSERT INTO presence (person_id, home, awake, in_meeting, mic_active, free, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(person_id) DO UPDATE SET home = excluded.home, awake = excluded.awake,
                in_meeting = excluded.in_meeting, mic_active = excluded.mic_active,
                free = excluded.free, updated_at = excluded.updated_at",
        )
        .bind(person)
        .bind(p.home)
        .bind(p.awake)
        .bind(p.in_meeting)
        .bind(p.mic_active)
        .bind(p.is_free())
        .bind(now)
        .execute(pool)
        .await?;
        sqlx::query("INSERT INTO presence_log (person_id, field, value, at) VALUES (?, ?, ?, ?)")
            .bind(person)
            .bind(field.as_str())
            .bind(value)
            .bind(now)
            .execute(pool)
            .await?;
        Ok(true)
    }
}
