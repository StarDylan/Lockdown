//! When nobody could be told (safety rule 5, `docs/routing.md`).
//!
//! A policy and people's rules decide who is told and how, but they can
//! all fail: Home Assistant is restarting, a phone was never set up, no
//! computer is on. If every notification an alarm sent has failed and
//! none is still to come, the hub stops following the rules and tries
//! everyone's phone and computers, then again every minute until one
//! gets through or someone acknowledges.

use super::*;

/// How often, and for how long, the hub keeps trying.
const RETRY_EVERY: Millis = MINUTE;
const RETRIES: i64 = 30;
/// A delivery that failed this recently isn't tried again straight away.
const JUST_NOW: Millis = 10_000;

impl Engine {
    /// When this round of notifications began: the alarm firing, or the
    /// last time it went back to Triggered.
    async fn round_start(&self, alarm_id: i64) -> Result<Millis> {
        Ok(sqlx::query_scalar(
            "SELECT COALESCE(MAX(at), 0) FROM alarm_events
             WHERE alarm_id = ? AND action IN ('triggered', 'unack', 'reopen')",
        )
        .bind(alarm_id)
        .fetch_one(&self.db)
        .await?)
    }

    /// (sent, failed) deliveries in this round.
    async fn delivery_counts(&self, alarm_id: i64, since: Millis) -> Result<(i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT COALESCE(SUM(outcome = 'sent'), 0), COALESCE(SUM(outcome != 'sent'), 0)
             FROM deliveries WHERE alarm_id = ? AND sent_at >= ?",
        )
        .bind(alarm_id)
        .bind(since)
        .fetch_one(&self.db)
        .await?)
    }

    /// After a layer or a rule has run: if everything sent so far failed
    /// and nothing more is scheduled, try everyone.
    pub(super) async fn check_told(&self, alarm_id: i64) -> Result<()> {
        let Some(alarm) = db::alarm(&self.db, alarm_id).await? else {
            return Ok(());
        };
        if alarm.state() != AlarmState::Triggered || alarm.held {
            return Ok(());
        }
        let since = self.round_start(alarm.id).await?;
        let (sent, failed) = self.delivery_counts(alarm.id, since).await?;
        if sent > 0 || failed == 0 {
            return Ok(());
        }
        let to_come: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM timers WHERE alarm_id = ? AND kind IN ('rule', 'retry')",
        )
        .bind(alarm.id)
        .fetch_one(&self.db)
        .await?;
        let already: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM alarm_events
             WHERE alarm_id = ? AND action = 'undelivered' AND at >= ?",
        )
        .bind(alarm.id)
        .bind(since)
        .fetch_one(&self.db)
        .await?;
        if to_come > 0 || already > 0 {
            return Ok(());
        }
        let why: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT error FROM deliveries
             WHERE alarm_id = ? AND sent_at >= ? AND error IS NOT NULL LIMIT 3",
        )
        .bind(alarm.id)
        .bind(since)
        .fetch_all(&self.db)
        .await?;
        let text = format!(
            "Nobody could be told ({}). Trying everyone's phone and computers, and again every minute.",
            why.join("; ")
        );
        tracing::warn!(alarm = alarm.id, "{text}");
        self.event(
            alarm.id,
            &Actor::default(),
            "undelivered",
            None,
            None,
            json!({ "text": text }),
        )
        .await?;
        self.try_everyone(&alarm, 0).await
    }

    /// A retry is due: stop if someone has been told since.
    pub(super) async fn retry_due(&self, alarm: &AlarmRow, attempt: i64) -> Result<()> {
        if alarm.state() != AlarmState::Triggered || alarm.held {
            return Ok(());
        }
        let since = self.round_start(alarm.id).await?;
        if self.delivery_counts(alarm.id, since).await?.0 > 0 {
            return Ok(());
        }
        self.try_everyone(alarm, attempt).await
    }

    /// Every person, phone and computers, whatever their rules say.
    /// Failures are only written down on the first try, so the delivery
    /// list doesn't fill with the same line every minute.
    async fn try_everyone(&self, alarm: &AlarmRow, attempt: i64) -> Result<()> {
        let layer = alarm.current_layer.max(1);
        let recent: Vec<(String, String)> = sqlx::query_as(
            "SELECT person_id, channel FROM deliveries WHERE alarm_id = ? AND sent_at >= ?",
        )
        .bind(alarm.id)
        .bind(self.now() - JUST_NOW)
        .fetch_all(&self.db)
        .await?;
        let mut told = vec![];
        for p in db::people(&self.db).await? {
            let mut ok = false;
            for channel in [Channel::Phone, Channel::Desktop] {
                if attempt == 0 && recent.contains(&(p.id.clone(), channel.as_str().to_string())) {
                    continue;
                }
                ok |= self
                    .deliver_once(alarm, &p.id, channel, layer, attempt == 0)
                    .await?;
            }
            if ok {
                // They count as reached: they show under People, and their
                // push is cleared when the alarm resolves.
                sqlx::query(
                    "INSERT OR IGNORE INTO alarm_people (alarm_id, person_id, layer, reached_at)
                     VALUES (?, ?, ?, ?)",
                )
                .bind(alarm.id)
                .bind(&p.id)
                .bind(layer)
                .bind(self.now())
                .execute(&self.db)
                .await?;
                told.push(p.name);
            }
        }
        let text = if !told.is_empty() {
            format!("Got through to {}.", Self::list_names(&told))
        } else if attempt < RETRIES {
            return self
                .schedule(
                    Some(alarm.id),
                    "retry",
                    attempt + 1,
                    self.now() + RETRY_EVERY,
                    None,
                )
                .await;
        } else {
            format!("Still nobody could be told after {RETRIES} minutes. Stopped trying.")
        };
        self.event(
            alarm.id,
            &Actor::default(),
            "last_resort",
            None,
            None,
            json!({ "text": text }),
        )
        .await
    }
}
