//! The trigger page's examples: the same call as curl, Python, a Home
//! Assistant action and JavaScript (ui.md, V25).

use serde_json::{json, Value};

/// The same call, four ways.
pub struct Examples {
    pub curl: String,
    pub python: String,
    pub home_assistant: String,
    pub javascript: String,
}

/// Python's spelling of a JSON value.
fn python(v: &Value, indent: usize) -> String {
    let pad = " ".repeat(indent + 4);
    let end = " ".repeat(indent);
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Array(a) if a.is_empty() => "[]".into(),
        Value::Array(a) => {
            let items: Vec<String> = a
                .iter()
                .map(|x| format!("{pad}{},", python(x, indent + 4)))
                .collect();
            format!("[\n{}\n{end}]", items.join("\n"))
        }
        Value::Object(o) if o.is_empty() => "{}".into(),
        Value::Object(o) => {
            let items: Vec<String> = o
                .iter()
                .map(|(k, x)| format!("{pad}{}: {},", json!(k), python(x, indent + 4)))
                .collect();
            format!("{{\n{}\n{end}}}", items.join("\n"))
        }
        other => other.to_string(),
    }
}

/// The Lockdown integration's action, in an automation. JSON values are
/// valid YAML, so each field's value is written as JSON.
fn home_assistant(service: &str, body: &Value) -> String {
    let action = body["action"].as_str().unwrap_or("trigger");
    let mut lines = vec![
        format!("action: lockdown.{action}"),
        "data:".into(),
        format!("  service: {}", json!(service)),
    ];
    if let Some(o) = body.as_object() {
        for (k, v) in o.iter().filter(|(k, _)| *k != "action") {
            lines.push(format!("  {k}: {v}"));
        }
    }
    lines.join("\n")
}

pub fn examples(base: &str, service: &str, body: &Value) -> Examples {
    let url = format!("{base}/api/v2/alerts");
    let compact = body.to_string();
    let pretty = serde_json::to_string_pretty(body).unwrap_or_default();
    let indented = pretty.replace('\n', "\n  ");
    Examples {
        curl: format!(
            "curl {url} \\\n  -H \"Authorization: Bearer $LOCKDOWN_KEY\" \\\n  -H \"Content-Type: application/json\" \\\n  -d '{}'",
            compact.replace('\'', "'\\''")
        ),
        python: format!(
            "import os\nimport requests\n\nr = requests.post(\n    \"{url}\",\n    headers={{\"Authorization\": f\"Bearer {{os.environ['LOCKDOWN_KEY']}}\"}},\n    json={},\n    timeout=10,\n)\nprint(r.json())",
            python(body, 4)
        ),
        home_assistant: home_assistant(service, body),
        javascript: format!(
            "const r = await fetch(\"{url}\", {{\n  method: \"POST\",\n  headers: {{\n    Authorization: `Bearer ${{process.env.LOCKDOWN_KEY}}`,\n    \"Content-Type\": \"application/json\",\n  }},\n  body: JSON.stringify({indented}),\n}});\nconsole.log(await r.json());"
        ),
    }
}
