use super::*;

fn people() -> Vec<PersonRow> {
    let p = |id: &str, roles: &str| PersonRow {
        id: id.into(),
        name: id.to_uppercase(),
        roles: roles.into(),
        ..PersonRow::default()
    };
    vec![p("dylan", "admin,member"), p("sam", "member")]
}

fn layer(targets: Vec<Target>) -> Layer {
    Layer {
        targets,
        after_minutes: 0,
    }
}

#[test]
fn layers_reach_the_right_people() {
    let ps = people();
    let ctx = AlarmCtx {
        person: Some("sam"),
        backup: Some("dylan"),
    };
    assert_eq!(
        resolve(&layer(vec![Target::Everyone]), &ctx, &ps),
        ["dylan", "sam"]
    );
    assert_eq!(
        resolve(&layer(vec![Target::AlarmPerson]), &ctx, &ps),
        ["sam"]
    );
    assert_eq!(resolve(&layer(vec![Target::Backup]), &ctx, &ps), ["dylan"]);
    let admins = Target::Role {
        role: "admin".into(),
    };
    assert_eq!(resolve(&layer(vec![admins]), &ctx, &ps), ["dylan"]);
    let both = vec![Target::Person { id: "sam".into() }, Target::AlarmPerson];
    assert_eq!(resolve(&layer(both), &ctx, &ps), ["sam"]);
}

#[test]
fn a_layer_that_reaches_nobody_goes_to_everyone() {
    let ps = people();
    let ctx = AlarmCtx {
        person: None,
        backup: None,
    };
    assert_eq!(
        resolve(&layer(vec![Target::AlarmPerson]), &ctx, &ps),
        ["dylan", "sam"]
    );
    let gone = Target::Person { id: "kim".into() };
    assert_eq!(resolve(&layer(vec![gone]), &ctx, &ps), ["dylan", "sam"]);
}

#[test]
fn targets_round_trip_through_the_form() {
    for t in [
        Target::Everyone,
        Target::Person { id: "sam".into() },
        Target::Role {
            role: "admin".into(),
        },
        Target::AlarmPerson,
        Target::Backup,
    ] {
        assert_eq!(Target::parse(&t.code()), Some(t));
    }
    assert_eq!(Target::parse("person:"), None);
    assert_eq!(Target::parse("nobody"), None);
}

#[test]
fn layer_start_times_add_up() {
    let p = builtin_policies()
        .into_iter()
        .find(|p| p.slug == "critical")
        .unwrap();
    assert_eq!(p.starts(), [0, 10]);
    assert!(builtin_policies().iter().any(|p| p.slug == DEFAULT_POLICY));
}

#[test]
fn everyone_starts_with_rules_for_every_level() {
    let rules = default_rules();
    for level in Level::ALL {
        assert!(rules
            .iter()
            .any(|r| r.level == level && r.delay_minutes == 0));
    }
}
