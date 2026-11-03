//! The `devices` table: desktop computers linked to a person (D18, D47).
//! Only a hash of each computer's token is stored.

use super::*;

#[derive(Debug, Clone, Default, FromRow, Serialize)]
pub struct DeviceRow {
    pub id: String,
    pub person_id: String,
    pub name: String,
    pub os: Option<String>,
    pub paired_at: Option<Millis>,
    pub last_seen_at: Option<Millis>,
    pub version: Option<String>,
    pub has_stream_deck: bool,
}

const DEVICE_COLS: &str =
    "id, person_id, name, os, paired_at, last_seen_at, version, has_stream_deck";

/// `Dylan's Mac` → `dylans_mac`, so HA's entities read
/// `binary_sensor.lockdown_dylans_mac_in_use`.
pub fn device_slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if (c.is_whitespace() || c == '-' || c == '_')
            && !out.is_empty()
            && !out.ends_with('_')
        {
            out.push('_');
        }
    }
    let out = out.trim_end_matches('_').to_string();
    if out.is_empty() {
        "computer".into()
    } else {
        out
    }
}

pub async fn devices(pool: &SqlitePool) -> Result<Vec<DeviceRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {DEVICE_COLS} FROM devices ORDER BY person_id, name"
    ))
    .fetch_all(pool)
    .await?)
}

pub async fn device(pool: &SqlitePool, id: &str) -> Result<Option<DeviceRow>> {
    Ok(
        sqlx::query_as(&format!("SELECT {DEVICE_COLS} FROM devices WHERE id = ?"))
            .bind(id)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn device_by_token(pool: &SqlitePool, token: &str) -> Result<Option<DeviceRow>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {DEVICE_COLS} FROM devices WHERE token_hash = ?"
    ))
    .bind(hash_token(token))
    .fetch_optional(pool)
    .await?)
}

/// Adds a computer and returns its id and its new token.
pub async fn create_device(
    pool: &SqlitePool,
    person: &str,
    name: &str,
    os: Option<&str>,
    now: Millis,
) -> Result<(String, String)> {
    let base = device_slug(name);
    let mut id = base.clone();
    let mut n = 2;
    while device(pool, &id).await?.is_some() {
        id = format!("{base}_{n}");
        n += 1;
    }
    let token = random_token();
    sqlx::query(
        "INSERT INTO devices (id, person_id, kind, name, os, token_hash, paired_at, last_seen_at)
         VALUES (?, ?, 'agent', ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(person)
    .bind(name)
    .bind(os)
    .bind(hash_token(&token))
    .bind(now)
    .bind(now)
    .execute(pool)
    .await?;
    Ok((id, token))
}

/// What the agent says about itself when it connects.
pub async fn device_hello(
    pool: &SqlitePool,
    id: &str,
    version: &str,
    os: &str,
    has_stream_deck: bool,
    now: Millis,
) -> Result<()> {
    sqlx::query(
        "UPDATE devices SET version = ?, os = ?, has_stream_deck = ?, last_seen_at = ? WHERE id = ?",
    )
    .bind(version)
    .bind(os)
    .bind(has_stream_deck)
    .bind(now)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn device_seen(pool: &SqlitePool, id: &str, now: Millis) -> Result<()> {
    sqlx::query("UPDATE devices SET last_seen_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_device(pool: &SqlitePool, id: &str) -> Result<()> {
    sqlx::query("DELETE FROM devices WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_read_well_in_entity_ids() {
        assert_eq!(device_slug("Dylan's Mac"), "dylans_mac");
        assert_eq!(device_slug("  Family PC (upstairs) "), "family_pc_upstairs");
        assert_eq!(device_slug("💻"), "computer");
    }

    #[tokio::test]
    async fn tokens_find_their_computer_and_names_stay_unique() {
        let pool = memory().await.unwrap();
        let p = PersonRow {
            id: "dylan".into(),
            name: "Dylan".into(),
            ..Default::default()
        };
        upsert_person(&pool, &p, 0).await.unwrap();
        let (a, ta) = create_device(&pool, "dylan", "Dylan's Mac", Some("macos"), 1)
            .await
            .unwrap();
        let (b, _) = create_device(&pool, "dylan", "Dylan's Mac", None, 2)
            .await
            .unwrap();
        assert_eq!((a.as_str(), b.as_str()), ("dylans_mac", "dylans_mac_2"));
        let found = device_by_token(&pool, &ta).await.unwrap().unwrap();
        assert_eq!(found.id, "dylans_mac");
        assert!(device_by_token(&pool, "nope").await.unwrap().is_none());
        delete_device(&pool, &a).await.unwrap();
        assert!(device_by_token(&pool, &ta).await.unwrap().is_none());
    }
}
