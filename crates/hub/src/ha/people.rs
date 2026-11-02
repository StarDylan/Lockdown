//! Presence from any HA entity (D45), people imported from HA persons,
//! and Acknowledge buttons pressed on iPhones.

use super::*;

/// Which HA entities feed which person's presence: (entity, person, field, states meaning yes).
pub(super) fn watched(people: &[PersonRow]) -> Vec<(String, String, Field, String)> {
    let mut v = vec![];
    for p in people {
        let sources = [
            (&p.ha_home_entity, Field::Home, &p.home_states),
            (&p.ha_awake_entity, Field::Awake, &p.awake_states),
            (&p.ha_calendar_entity, Field::InMeeting, &p.meeting_states),
        ];
        for (entity, field, yes) in sources {
            if let Some(e) = entity.as_deref().filter(|e| !e.is_empty()) {
                v.push((e.to_string(), p.id.clone(), field, yes.clone()));
            }
        }
    }
    v
}

/// Re-reads one person's presence from the cached HA states, e.g. after
/// their entities were changed on the People page. A field with no entity
/// becomes unknown.
pub async fn refresh_person(engine: &Engine, cache: &HaCache, p: &PersonRow) -> Result<()> {
    let sources = [
        (&p.ha_home_entity, Field::Home, &p.home_states),
        (&p.ha_awake_entity, Field::Awake, &p.awake_states),
        (&p.ha_calendar_entity, Field::InMeeting, &p.meeting_states),
    ];
    for (entity, field, yes) in sources {
        let value = entity
            .as_deref()
            .and_then(|e| cache.state(e))
            .and_then(|st| db::state_matches(yes, &st.state));
        engine.presence_changed(&p.id, field, value).await?;
    }
    Ok(())
}

/// Creates a hub person for each HA person the hub doesn't know yet.
pub(super) async fn import_people(engine: &Engine, states: &[Value]) -> Result<()> {
    let known = db::people(&engine.db).await?;
    for s in states {
        let Some(entity) = s["entity_id"].as_str() else {
            continue;
        };
        let Some(id) = entity.strip_prefix("person.") else {
            continue;
        };
        if known
            .iter()
            .any(|p| p.id == id || p.ha_person_entity.as_deref() == Some(entity))
        {
            continue;
        }
        let attrs = &s["attributes"];
        let device = attrs["device_trackers"]
            .as_array()
            .and_then(|d| d.iter().filter_map(Value::as_str).next())
            .and_then(|t| t.strip_prefix("device_tracker."))
            .map(str::to_string);
        let p = PersonRow {
            id: id.to_string(),
            name: attrs["friendly_name"].as_str().unwrap_or(id).to_string(),
            ha_person_entity: Some(entity.to_string()),
            ha_notify_service: device.as_ref().map(|d| format!("mobile_app_{d}")),
            ha_home_entity: Some(entity.to_string()),
            home_states: "home".into(),
            ha_awake_entity: device.as_ref().map(|d| format!("binary_sensor.{d}_focus")),
            awake_states: "off".into(),
            ha_calendar_entity: None,
            meeting_states: "on".into(),
            roles: "member".into(),
        };
        tracing::info!(person = %p.id, notify = ?p.ha_notify_service, "imported person from Home Assistant");
        let now = engine.clock.now();
        db::upsert_person(&engine.db, &p, now).await?;
        db::audit(
            &engine.db,
            now,
            None,
            "person",
            &p.id,
            &json!({ "imported_from": entity }),
        )
        .await?;
    }
    Ok(())
}

pub(super) async fn apply_state(engine: &Engine, entity: &str, state: &str) -> Result<()> {
    let people = db::people(&engine.db).await?;
    for (e, person, field, yes) in watched(&people) {
        if e == entity {
            engine
                .presence_changed(&person, field, db::state_matches(&yes, state))
                .await?;
        }
    }
    Ok(())
}

pub(super) async fn on_action(engine: &Engine, data: &Value) -> Result<()> {
    let Some(parsed) = data["action"].as_str().and_then(parse_action) else {
        return Ok(());
    };
    let note = data["reply_text"]
        .as_str()
        .or_else(|| data["textInput"].as_str())
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty());
    tracing::info!(alarm = parsed.alarm_id, person = %parsed.person_id, "acknowledged from iPhone");
    engine
        .act(
            parsed.alarm_id,
            Action::Ack { note },
            &Actor::person(&parsed.person_id, "iPhone"),
        )
        .await
}
