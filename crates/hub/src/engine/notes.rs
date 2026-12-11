//! Editing a note: only the person who wrote it can (V47).

use super::{Actor, Engine};
use anyhow::{bail, Result};

impl Engine {
    /// Replaces the text of a note `by` wrote. Returns the incident number.
    pub async fn edit_note(&self, id: i64, by: &Actor, text: &str) -> Result<i64> {
        let text = text.trim();
        if text.is_empty() {
            bail!("a note can't be empty");
        }
        let text: String = text.chars().take(2000).collect();
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let found: Option<(i64, Option<i64>)> = sqlx::query_as(
            "SELECT incident, person_id FROM log_entries WHERE id = ? AND kind = 'note'",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((incident, writer)) = found else {
            bail!("there's no such note");
        };
        if writer.is_none() || writer != by.person_id() {
            bail!("only the person who wrote a note can edit it");
        }
        sqlx::query("UPDATE log_entries SET text = ?, edited_at = ? WHERE id = ?")
            .bind(&text)
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        // The list shows the newest note; keep it in step if this is that one.
        let newest: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM log_entries WHERE incident = ? AND kind = 'note' ORDER BY at DESC, id DESC LIMIT 1",
        )
        .bind(incident)
        .fetch_optional(&mut *tx)
        .await?;
        if newest == Some(id) {
            sqlx::query("UPDATE incidents SET last_note = ? WHERE number = ?")
                .bind(&text)
                .bind(incident)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.announce([incident]);
        Ok(incident)
    }
}
