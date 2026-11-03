//! Outgoing iPhone pushes: what the engine sends, and the trait the Home
//! Assistant connection implements. Desktop alerts go through
//! `crate::agents`.

use anyhow::Result;
use async_trait::async_trait;
use lockdown_protocol::Level;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PushKind {
    Alert,
    Repeat,
    /// "Send a test push" on the People page: quiet, no buttons.
    Test,
}

/// A push to one person's iPhone through Home Assistant.
#[derive(Debug, Clone, Serialize)]
pub struct PushMessage {
    pub notify_service: String,
    pub person_id: String,
    pub alarm_id: i64,
    pub level: Level,
    pub kind: PushKind,
    pub title: String,
    pub message: String,
    /// Opens the alarm on the hub page.
    pub url: String,
    pub is_drill: bool,
}

impl PushMessage {
    /// Groups every push for one alarm, so a later one replaces it and it
    /// can be cleared.
    pub fn tag(&self) -> String {
        tag_for(self.alarm_id)
    }
}

pub fn tag_for(alarm_id: i64) -> String {
    format!("lockdown-{alarm_id}")
}

/// Notification action identifiers. The alarm and person are encoded so
/// the action event alone says who acked what.
pub fn ack_action(alarm_id: i64, person_id: &str) -> String {
    format!("LOCKDOWN_ACK:{alarm_id}:{person_id}")
}
pub fn ack_note_action(alarm_id: i64, person_id: &str) -> String {
    format!("LOCKDOWN_ACKNOTE:{alarm_id}:{person_id}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAction {
    pub alarm_id: i64,
    pub person_id: String,
    pub with_note: bool,
}

pub fn parse_action(action: &str) -> Option<ParsedAction> {
    let mut parts = action.splitn(3, ':');
    let kind = parts.next()?;
    let with_note = match kind {
        "LOCKDOWN_ACK" => false,
        "LOCKDOWN_ACKNOTE" => true,
        _ => return None,
    };
    Some(ParsedAction {
        alarm_id: parts.next()?.parse().ok()?,
        person_id: parts.next()?.to_string(),
        with_note,
    })
}

#[async_trait]
pub trait Notifier: Send + Sync {
    async fn push(&self, msg: &PushMessage) -> Result<()>;
    /// Removes an alarm's push from the lock screen.
    async fn clear_push(&self, notify_service: &str, alarm_id: i64) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_round_trip() {
        assert_eq!(
            parse_action(&ack_action(12, "sam")),
            Some(ParsedAction {
                alarm_id: 12,
                person_id: "sam".into(),
                with_note: false
            })
        );
        assert!(
            parse_action(&ack_note_action(3, "dylan"))
                .unwrap()
                .with_note
        );
        assert_eq!(parse_action("SOMETHING_ELSE"), None);
        assert_eq!(parse_action("LOCKDOWN_ACK:x:sam"), None);
    }
}
