//! Editing and deleting a note: only the person who wrote it can (V47, V55).

use super::{Actor, Engine, Tx};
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
        let incident = writer_check(&mut tx, id, by, "edit").await?;
        sqlx::query("UPDATE log_entries SET text = ?, edited_at = ? WHERE id = ?")
            .bind(&text)
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        refresh_last_note(&mut tx, incident).await?;
        tx.commit().await?;
        self.announce([incident]);
        Ok(incident)
    }

    /// Deletes a note `by` wrote, leaving no trace. Returns the incident number.
    pub async fn delete_note(&self, id: i64, by: &Actor) -> Result<i64> {
        let _w = self.write.lock().await;
        let mut tx = self.db.begin().await?;
        let incident = writer_check(&mut tx, id, by, "delete").await?;
        sqlx::query("DELETE FROM log_entries WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        refresh_last_note(&mut tx, incident).await?;
        tx.commit().await?;
        self.announce([incident]);
        Ok(incident)
    }
}

/// The note's incident, if `by` wrote it.
async fn writer_check(tx: &mut Tx<'_>, id: i64, by: &Actor, verb: &str) -> Result<i64> {
    let found: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT incident, person_id FROM log_entries WHERE id = ? AND kind = 'note'",
    )
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?;
    let Some((incident, writer)) = found else {
        bail!("there's no such note");
    };
    if writer.is_none() || writer != by.person_id() {
        bail!("only the person who wrote a note can {verb} it");
    }
    Ok(incident)
}

/// The list shows an incident's newest note; keeps it in step after a note
/// is edited or deleted.
pub(super) async fn refresh_last_note(tx: &mut Tx<'_>, incident: i64) -> Result<()> {
    sqlx::query(
        "UPDATE incidents SET last_note = (SELECT text FROM log_entries
           WHERE incident = ?1 AND kind = 'note' ORDER BY at DESC, id DESC LIMIT 1)
         WHERE number = ?1",
    )
    .bind(incident)
    .execute(&mut **tx)
    .await?;
    Ok(())
}
