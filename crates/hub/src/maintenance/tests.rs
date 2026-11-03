use super::*;
use crate::db;
use chrono::NaiveDate;

fn at(d: u32, h: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 11, d)
        .unwrap()
        .and_hms_opt(h, 5, 0)
        .unwrap()
}

#[test]
fn runs_once_a_day_after_three() {
    assert!(due(None, at(3, 14)));
    // Same day: no.
    assert!(!due(Some(at(3, 3)), at(3, 23)));
    // Next day, before 3 AM: not yet.
    assert!(!due(Some(at(3, 3)), at(4, 2)));
    assert!(due(Some(at(3, 3)), at(4, 3)));
    // Started at 2 PM, so tomorrow's run is still after 3 AM.
    assert!(due(Some(at(3, 14)), at(4, 3)));
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lockdown-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// `VACUUM INTO` from sqlx's in-memory database writes nothing, so the
/// backup tests use a real file, as the hub does.
async fn file_db(dir: &Path) -> SqlitePool {
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    db::open(&src.join("lockdown.db")).await.unwrap()
}

const NOW: Millis = 1_793_000_000_000;

#[tokio::test]
async fn backup_writes_a_copy_and_keeps_fourteen() {
    let dir = temp_dir("backup");
    let pool = file_db(&dir).await;
    db::set_setting(&pool, "marker", "yes").await.unwrap();
    // Twenty older copies, and something that isn't a backup.
    for d in 1..=20 {
        std::fs::write(dir.join(format!("lockdown-2020-01-{d:02}.db")), b"old").unwrap();
    }
    std::fs::write(dir.join("notes.txt"), b"mine").unwrap();

    let (path, kept) = backup(&pool, &dir, NOW).await.unwrap();
    assert_eq!(kept, KEEP_BACKUPS);
    assert!(dir.join("notes.txt").exists());
    assert!(!dir.join("lockdown-2020-01-07.db").exists());
    assert!(dir.join("lockdown-2020-01-08.db").exists());

    // The copy is a real database with the data in it.
    let copy = db::open(&path).await.unwrap();
    assert_eq!(
        db::get_setting(&copy, "marker").await.unwrap().as_deref(),
        Some("yes")
    );
    copy.close().await;

    // A second run the same day replaces today's copy.
    let (again, kept) = backup(&pool, &dir, NOW + 1000).await.unwrap();
    assert_eq!((again, kept), (path, KEEP_BACKUPS));
    std::fs::remove_dir_all(&dir).unwrap();
}

async fn alarm(pool: &SqlitePool, resolved_at: Option<Millis>, firing: bool) -> i64 {
    let state = if resolved_at.is_some() {
        "resolved"
    } else {
        "triggered"
    };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO alarms (label_key, alertname, title, labels_json, level, original_level,
            policy, kind, state, source_firing, fired_at, resolved_at)
         VALUES ('k', 'A', 'A', '{}', 3, 3, 'household', 'condition', ?, ?, 0, ?) RETURNING id",
    )
    .bind(state)
    .bind(firing)
    .bind(resolved_at)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO alarm_events (alarm_id, at, action) VALUES (?, 0, 'triggered')")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    id
}

#[tokio::test]
async fn prune_removes_only_what_is_past_keeping() {
    let pool = db::memory().await.unwrap();
    let old = alarm(&pool, Some(NOW - KEEP_ALARMS - 1), false).await;
    let recent = alarm(&pool, Some(NOW - DAY), false).await;
    let still_firing = alarm(&pool, Some(NOW - KEEP_ALARMS - 1), true).await;
    let active = alarm(&pool, None, true).await;
    for at in [NOW - KEEP_PRESENCE_LOG - 1, NOW - DAY] {
        sqlx::query(
            "INSERT INTO presence_log (person_id, field, value, at) VALUES ('dylan', 'home', 1, ?)",
        )
        .bind(at)
        .execute(&pool)
        .await
        .unwrap();
    }
    for at in [NOW - KEEP_AUDIT - 1, NOW - DAY] {
        db::audit(&pool, at, None, "policy", "x", &serde_json::json!({}))
            .await
            .unwrap();
    }

    let p = prune(&pool, NOW).await.unwrap();
    assert_eq!(
        p,
        Pruned {
            alarms: 1,
            presence_log: 1,
            audit_log: 1,
            sessions: 0
        }
    );
    let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM alarms ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, vec![recent, still_firing, active]);
    // The old alarm's timeline went with it.
    let events: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM alarm_events WHERE alarm_id = ?")
        .bind(old)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(events, 0);
}

#[tokio::test]
async fn nightly_records_what_it_did() {
    let dir = temp_dir("nightly");
    let pool = file_db(&dir).await;
    let r = nightly(&pool, &dir, NOW).await;
    assert_eq!(r.error, None);
    assert_eq!(r.kept, 1);
    save(&pool, &r).await.unwrap();
    assert_eq!(last_run(&pool).await, Some(r.clone()));
    let (text, ok) = describe(Some(&r));
    assert!(ok && text.contains("1 kept"), "{text}");
    std::fs::remove_dir_all(&dir).unwrap();
}
