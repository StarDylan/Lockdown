//! Helpers for the escalation scenarios: people, contact methods, rules,
//! policies, and moving the clock.

use super::World;
use crate::db::{self, LayerFields, Person, PolicyFields, RuleFields, ServiceFields};
use crate::engine::Actor;
use crate::model::{Condition, IfUnknown, Level, MethodKind};
use crate::time::MINUTE;

/// One layer: delay in minutes, and its people (empty with `everyone`).
pub(crate) struct L(pub i64, pub bool, pub Vec<i64>);

impl World {
    /// A person with no rules (new people get defaults; these tests set their own).
    pub async fn person(&self, name: &str) -> Person {
        let db = &self.engine.db;
        let p = db::sign_in_person(db, &format!("sub-{name}"), name, None, false, 0)
            .await
            .unwrap();
        self.clear_rules(p.id).await;
        p
    }
    pub async fn clear_rules(&self, person: i64) {
        sqlx::query("DELETE FROM notification_rules WHERE person_id = ?")
            .bind(person)
            .execute(&self.engine.db)
            .await
            .unwrap();
    }
    pub fn dylan_id(&self) -> i64 {
        match &self.dylan {
            Actor::Person(p) => p.id,
            Actor::Source(_) => unreachable!(),
        }
    }
    pub async fn method(&self, person: i64, kind: MethodKind, name: &str) -> i64 {
        db::create_contact_method(&self.engine.db, person, kind, name, "", 0)
            .await
            .unwrap()
    }
    /// A rule: list (an urgency or Resolved), delay, the method (by ID),
    /// style, repeat, conditions.
    #[allow(clippy::too_many_arguments)]
    pub async fn rule(
        &self,
        person: i64,
        level: impl Into<Level>,
        delay_min: i64,
        method: i64,
        style: &str,
        repeat_min: i64,
        conditions: &str,
    ) {
        let m = db::contact_method(&self.engine.db, method)
            .await
            .unwrap()
            .unwrap();
        let f = RuleFields {
            level: level.into(),
            delay_min,
            contact_method_id: Some(method),
            kind: m.kind(),
            style: style.into(),
            repeat_min,
            conditions: Condition::parse_list(conditions),
            if_unknown: IfUnknown::Notify,
        };
        db::create_rule(&self.engine.db, person, &f, 0)
            .await
            .unwrap();
    }
    /// Makes a policy and gives it to the service.
    pub async fn policy(&mut self, name: &str, layers: Vec<L>, repeat_count: i64) -> i64 {
        let f = PolicyFields {
            name: name.into(),
            description: String::new(),
            repeat_count,
            layers: layers
                .into_iter()
                .map(|L(delay_min, everyone, people)| LayerFields {
                    delay_min,
                    everyone,
                    people,
                    conditions: vec![],
                    if_unknown: IfUnknown::Notify,
                })
                .collect(),
        };
        let id = db::create_policy(&self.engine.db, &f, 0).await.unwrap();
        self.edit_service(|s| s.policy_id = Some(id)).await;
        id
    }
    /// Gives a policy's layer (from 0) an "Only if", e.g. "home", and
    /// whether it waits when presence is unknown.
    pub async fn only_if(&self, policy: i64, layer: i64, conditions: &str, wait: bool) {
        sqlx::query(
            "UPDATE policy_layers SET conditions = ?, if_unknown = ?
             WHERE policy_id = ? AND position = ?",
        )
        .bind(conditions)
        .bind(if wait { "wait" } else { "notify" })
        .bind(policy)
        .bind(layer)
        .execute(&self.engine.db)
        .await
        .unwrap();
    }
    /// Makes every one of a person's rules wait when presence is unknown.
    pub async fn rules_wait(&self, person: i64) {
        sqlx::query("UPDATE notification_rules SET if_unknown = 'wait' WHERE person_id = ?")
            .bind(person)
            .execute(&self.engine.db)
            .await
            .unwrap();
    }
    pub async fn edit_service(&mut self, f: impl FnOnce(&mut ServiceFields)) {
        let mut fields = self.service.fields();
        f(&mut fields);
        let db = &self.engine.db;
        db::update_service(db, self.service.id, &fields)
            .await
            .unwrap();
        self.service = db::service(db, self.service.id).await.unwrap().unwrap();
    }
    /// Moves the clock on and runs whatever is due.
    pub async fn tick(&self, minutes: i64) {
        self.clock.advance(minutes * MINUTE);
        self.engine.run_due().await.unwrap();
    }
    /// Contact method names notified so far, in order, then forgets them.
    pub fn sent(&self) -> Vec<String> {
        let names = self.out.log().into_iter().map(|(m, _, _)| m).collect();
        self.out.clear();
        names
    }
    /// The timeline, oldest first: "text" or "text — detail".
    pub async fn story(&self, n: i64) -> Vec<String> {
        let mut log = db::timeline(&self.engine.db, n).await.unwrap();
        log.reverse();
        log.into_iter()
            .map(|e| match e.detail {
                Some(d) => format!("{} — {d}", e.text),
                None => e.text,
            })
            .collect()
    }
    pub async fn assigned(&self, n: i64) -> Vec<String> {
        db::assignees(&self.engine.db, n)
            .await
            .unwrap()
            .into_iter()
            .map(|a| a.name)
            .collect()
    }
}
