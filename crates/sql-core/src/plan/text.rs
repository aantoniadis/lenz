//! A plan as text, each step with all the database says of it: made from the JSON, so nothing is asked again.
use serde_json::Value;

/// The most lines written.
const LINES: usize = 20_000;

/// PostgreSQL's or DuckDB's JSON as an indented text.
pub fn written(json: &Value) -> String {
    let mut out = Vec::new();
    let roots: Vec<&Value> = match json { Value::Array(a) => a.iter().collect(), v => vec![v] };
    for root in roots { step(root.get("Plan").unwrap_or(root), 0, &mut out); if let Some(rest) = root.as_object().filter(|o| o.contains_key("Plan")) { said(rest, 0, &mut out); } }
    if out.len() >= LINES { out.push("…".into()); }
    out.join("\n")
}

fn step(v: &Value, depth: usize, out: &mut Vec<String>) {
    // As deep as the reader of JSON goes, so this ends.
    let Some(o) = v.as_object().filter(|_| out.len() < LINES) else { return };
    let name = ["Node Type", "operator_name", "operator_type", "name"].iter().find_map(|k| o.get(*k)?.as_str());
    if let Some(name) = name { out.push(format!("{}{}{}", "    ".repeat(depth), if depth > 0 { "→ " } else { "" }, name.trim())); }
    said(o, depth, out);
    let deeper = depth + usize::from(name.is_some());
    for c in ["Plans", "children"].iter().filter_map(|k| o.get(*k)?.as_array()).flatten() { step(c, deeper, out); }
}

/// What a step says of itself, a line each.
fn said(o: &serde_json::Map<String, Value>, depth: usize, out: &mut Vec<String>) {
    let pad = format!("{}  ", "    ".repeat(depth));
    for (k, v) in o {
        if matches!(k.as_str(), "Plan" | "Plans" | "children" | "Node Type" | "name" | "operator_name") { continue; }
        match v {
            Value::Object(o) => for (k, v) in o { if out.len() < LINES { out.push(format!("{pad}{k}: {}", plain(v))); } },
            Value::Null => {}
            v if out.len() < LINES => { let v = plain(v); if !v.is_empty() { out.push(format!("{pad}{k}: {v}")); } }
            _ => {}
        }
    }
}

fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().replace('\n', " "),
        Value::Array(a) => a.iter().map(plain).collect::<Vec<_>>().join(", "),
        v => v.to_string(),
    }
}

/// SQLite's rows as its own shell draws them.
pub fn lite(json: &Value) -> Option<String> {
    let rows: crate::db::Table = serde_json::from_value(json.clone()).ok()?;
    Some(crate::meta::plan(crate::connections::Kind::Sqlite, &rows))
}
