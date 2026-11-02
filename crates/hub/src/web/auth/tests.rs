use super::*;

#[test]
fn only_local_next_paths() {
    assert_eq!(safe_next(Some("/alarms/3")), "/alarms/3");
    assert_eq!(safe_next(Some("//evil.example")), "/");
    assert_eq!(safe_next(Some("https://evil.example")), "/");
    assert_eq!(safe_next(None), "/");
}

#[test]
fn matches_people_by_name_or_username() {
    let people = vec![
        PersonRow {
            id: "dylan".into(),
            name: "Dylan".into(),
            ..PersonRow::default()
        },
        PersonRow {
            id: "sam".into(),
            name: "Sam".into(),
            ..PersonRow::default()
        },
    ];
    let c = |name: Option<&str>, user: Option<&str>, email: Option<&str>| Claims {
        sub: "x".into(),
        name: name.map(Into::into),
        username: user.map(Into::into),
        email: email.map(Into::into),
        groups: vec![],
    };
    assert_eq!(
        auto_match(&people, &c(Some("Dylan Starink"), None, None))
            .unwrap()
            .id,
        "dylan"
    );
    assert_eq!(
        auto_match(&people, &c(None, Some("sam"), None)).unwrap().id,
        "sam"
    );
    assert_eq!(
        auto_match(&people, &c(None, None, Some("dylan@example.com")))
            .unwrap()
            .id,
        "dylan"
    );
    assert!(auto_match(&people, &c(Some("Alex"), None, None)).is_none());
}
