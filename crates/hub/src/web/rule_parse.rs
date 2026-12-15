//! Reading a submitted notification rule form (notifications.md).

use super::{bad_request, form_values, WebResult};
use crate::db::{self, RuleFields};
use crate::model::{Condition, IfUnknown, Level, MethodKind, Signal};

/// Reads the rule form; the style falls back to the method's first one.
pub async fn parse(
    s: &super::AppState,
    person: i64,
    body: &[u8],
) -> WebResult<Result<RuleFields, (RuleFields, String)>> {
    let one = |k: &str| form_values(body, k).pop().unwrap_or_default();
    let (method, kind) = match one("target").split_once(':') {
        Some(("method", id)) => {
            let m = db::contact_method(&s.engine.db, id.parse().unwrap_or(0))
                .await?
                .filter(|m| m.person_id == person)
                .ok_or_else(|| bad_request("That contact method isn't this person's."))?;
            (Some(m.id), m.kind())
        }
        Some(("every", k)) => (None, MethodKind::parse(k).unwrap_or(MethodKind::Push)),
        _ => (None, MethodKind::Push),
    };
    let level = Level::parse(&one("urgency")).unwrap_or(Level::Emergency);
    let style = Some(one(&format!("style_{}", kind.as_str())))
        .filter(|st| kind.has_style(st))
        .unwrap_or_else(|| kind.styles()[0].0.to_string());
    // A Resolved rule runs once, when the incident resolves: no delay or
    // repeats, and a desktop shows it as a banner (V59).
    let resolved = level.is_resolved();
    let style = match kind {
        MethodKind::Desktop if resolved => "banner".to_string(),
        _ => style,
    };
    let (conditions, if_unknown) = conditions(body, "");
    let num = |k: &str| one(k).trim().parse::<i64>();
    let f = RuleFields {
        level,
        delay_min: if resolved {
            0
        } else {
            num("delay").unwrap_or(-1)
        },
        contact_method_id: method,
        kind,
        style,
        repeat_min: if resolved || one("repeats").is_empty() {
            0
        } else {
            num("repeat").unwrap_or(-1)
        },
        conditions,
        if_unknown,
    };
    let error = if !(0..=1440).contains(&f.delay_min) {
        Some("When is 0 to 1440 minutes after being assigned.")
    } else if !(0..=1440).contains(&f.repeat_min)
        || (!resolved && !one("repeats").is_empty() && f.repeat_min < 1)
    {
        Some("Repeats are every 1 to 1440 minutes.")
    } else {
        None
    };
    Ok(match error {
        Some(e) => Err((f, e.into())),
        None => Ok(f),
    })
}

/// Reads an "Only if" table: `if_home{suffix}` is "yes", "no" or empty for
/// either, and `unknown{suffix}` is "wait" or "notify". Shared by rules and
/// policy layers (where the suffix is `_N`).
pub fn conditions(body: &[u8], suffix: &str) -> (Vec<Condition>, IfUnknown) {
    let one = |k: &str| form_values(body, k).pop().unwrap_or_default();
    let cs = Signal::ALL
        .iter()
        .filter_map(
            |sig| match one(&format!("if_{}{suffix}", sig.as_str())).as_str() {
                "yes" => Some(Condition {
                    signal: *sig,
                    want: true,
                }),
                "no" => Some(Condition {
                    signal: *sig,
                    want: false,
                }),
                _ => None,
            },
        )
        .collect();
    (cs, IfUnknown::parse(&one(&format!("unknown{suffix}"))))
}
