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
    let d = std::env::temp_dir().join(format!("lockdown-v2-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

const NOW: Millis = 1_793_000_000_000;

/// `VACUUM INTO` from an in-memory database writes nothing, so this uses
/// a real file, as the hub does.
#[tokio::test]
async fn backup_writes_a_copy_and_keeps_fourteen() {
    let dir = temp_dir("backup");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let pool = db::open(&dir.join("src/lockdown.db")).await.unwrap();
    db::sign_in_person(&pool, "s-dylan", "Dylan", None, true, 0)
        .await
        .unwrap();
    for d in 1..=20 {
        std::fs::write(dir.join(format!("lockdown-2020-01-{d:02}.db")), b"old").unwrap();
    }
    std::fs::write(dir.join("notes.txt"), b"mine").unwrap();

    let r = nightly(&pool, &dir, NOW).await;
    assert_eq!(r.error, None);
    let file = r.file.clone().unwrap();
    assert!(dir.join("notes.txt").exists());
    assert!(!dir.join("lockdown-2020-01-07.db").exists());
    assert!(dir.join("lockdown-2020-01-08.db").exists());

    // The copy is a real database with the data in it.
    let copy = db::open(&dir.join(&file)).await.unwrap();
    assert_eq!(db::people(&copy).await.unwrap()[0].name, "Dylan");

    save(&pool, &r).await.unwrap();
    assert_eq!(last_run(&pool).await.unwrap(), Some(r));
    assert_eq!(last_success(&pool).await.unwrap(), Some(NOW));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_failed_backup_is_kept_but_not_counted_as_a_success() {
    let pool = db::memory().await.unwrap();
    let dir = temp_dir("fail");
    std::fs::create_dir_all(&dir).unwrap();
    // A file where the folder should be.
    let blocked = dir.join("blocked");
    std::fs::write(&blocked, b"x").unwrap();
    let r = nightly(&pool, &blocked, NOW).await;
    assert!(r.error.is_some(), "{r:?}");
    save(&pool, &r).await.unwrap();
    assert!(last_run(&pool)
        .await
        .unwrap()
        .unwrap()
        .describe()
        .contains("failed"));
    assert_eq!(last_success(&pool).await.unwrap(), None);
    let _ = std::fs::remove_dir_all(&dir);
}
