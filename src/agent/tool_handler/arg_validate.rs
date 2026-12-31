// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde_json::{Map, Value};

const UNSUPPORTED_KEYWORDS: &[&str] = &[
    "anyOf",
    "oneOf",
    "allOf",
    "$ref",
    "if",
    "then",
    "else",
    "not",
    "dependentRequired",
    "dependentSchemas",
];

const ROOT_META_KEYS: &[&str] = &[
    "explanation",
    "description",
    "reasoning",
    "reason",
    "rationale",
    "thought",
    "thoughts",
    "verbose",
    "format",
];

const MAX_REPORTED_ISSUES: usize = 12;
const MAX_LISTED_NAMES: usize = 16;

struct Issue {
    path: String,
    message: String,
}

pub fn parse_error_feedback(tool_name: &str, schema: Option<&Value>) -> String {
    let mut msg = format!(
        "Tool call rejected before execution: the JSON arguments for '{tool_name}' could not \
         be parsed (they were truncated or malformed), so the call was NOT executed. \
         Re-emit the tool call with complete, valid JSON arguments."
    );
    if let Some(excerpt) = schema_excerpt(schema) {
        msg.push_str("\nExpected argument schema:\n");
        msg.push_str(&excerpt);
    }
    msg
}

pub fn strip_null_optionals(schema: &Value, args: &mut Value) {
    if let (Some(schema_obj), Some(obj)) = (schema.as_object(), args.as_object_mut()) {
        strip_null_object(schema_obj, obj, 0);
    }
}

fn strip_null_object(schema: &Map<String, Value>, obj: &mut Map<String, Value>, depth: usize) {
    if depth > 16 || has_unsupported_keyword(schema) {
        return;
    }
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let properties = schema.get("properties").and_then(Value::as_object);
    obj.retain(|key, value| {
        if !value.is_null() || required.contains(&key.as_str()) {
            return true;
        }
        properties
            .and_then(|props| props.get(key))
            .and_then(Value::as_object)
            .is_some_and(is_nullable_decl)
    });
    let Some(properties) = properties else {
        return;
    };
    for (key, value) in obj.iter_mut() {
        let Some(decl) = properties.get(key).and_then(Value::as_object) else {
            continue;
        };
        match value {
            Value::Object(child) => strip_null_object(decl, child, depth + 1),
            Value::Array(items) => {
                if let Some(item_schema) = decl.get("items").and_then(Value::as_object) {
                    for item in items.iter_mut() {
                        if let Value::Object(child) = item {
                            strip_null_object(item_schema, child, depth + 1);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn is_nullable_decl(decl: &Map<String, Value>) -> bool {
    decl.get("nullable").and_then(Value::as_bool).unwrap_or(false)
        || declared_types(decl).contains(&"null")
}

pub fn validate_args_against_schema(
    tool_name: &str,
    schema: &Value,
    args: &Value,
) -> Option<String> {
    let schema_obj = schema.as_object()?;
    if schema_obj.get("type").and_then(Value::as_str) != Some("object") {
        return None;
    }
    if has_unsupported_keyword(schema_obj) {
        return None;
    }

    let Some(args_obj) = args.as_object() else {
        return Some(format!(
            "Tool call rejected before execution: '{tool_name}' expects a JSON object of \
             arguments but received {}. Re-emit the call with an argument object.{}",
            json_type_name(args),
            schema_excerpt(Some(schema))
                .map(|s| format!("\nExpected argument schema:\n{s}"))
                .unwrap_or_default()
        ));
    };

    let mut issues: Vec<Issue> = Vec::new();
    check_object(schema_obj, args_obj, "", true, &mut issues);
    if issues.is_empty() {
        return None;
    }

    let mut msg = format!(
        "Tool call rejected before execution: invalid arguments for '{tool_name}'."
    );
    for issue in issues.iter().take(MAX_REPORTED_ISSUES) {
        let location = if issue.path.is_empty() {
            "(arguments)"
        } else {
            issue.path.as_str()
        };
        msg.push_str(&format!("\n- {location}: {}", issue.message));
    }
    if issues.len() > MAX_REPORTED_ISSUES {
        msg.push_str(&format!(
            "\n- ... and {} more problem(s)",
            issues.len() - MAX_REPORTED_ISSUES
        ));
    }
    if let Some(excerpt) = schema_excerpt(Some(schema)) {
        msg.push_str("\nExpected argument schema:\n");
        msg.push_str(&excerpt);
    }
    msg.push_str("\nRe-emit the tool call with corrected arguments. The tool was NOT executed.");
    Some(msg)
}

fn has_unsupported_keyword(schema: &Map<String, Value>) -> bool {
    UNSUPPORTED_KEYWORDS.iter().any(|k| schema.contains_key(*k))
}

fn join_path(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_string()
    } else {
        format!("{parent}.{key}")
    }
}

fn check_object(
    schema: &Map<String, Value>,
    obj: &Map<String, Value>,
    path: &str,
    root: bool,
    issues: &mut Vec<Issue>,
) {
    let properties = schema.get("properties").and_then(Value::as_object);
    let additional = schema.get("additionalProperties");
    let open_by_pattern = schema.contains_key("patternProperties");
    let unknown_keys: Vec<&str> = match properties {
        Some(props) => obj
            .keys()
            .map(String::as_str)
            .filter(|k| !props.contains_key(*k))
            .collect(),
        None => Vec::new(),
    };

    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for key in required.iter().filter_map(Value::as_str) {
            match obj.get(key) {
                None => {
                    let hint = closest_name(key, unknown_keys.iter().copied())
                        .map(|found| format!(" (you passed '{found}'; rename it to '{key}')"))
                        .unwrap_or_default();
                    issues.push(Issue {
                        path: join_path(path, key),
                        message: format!("missing required property{hint}"),
                    });
                }
                Some(Value::Null) => issues.push(Issue {
                    path: join_path(path, key),
                    message: "required property is null; provide a value".to_string(),
                }),
                Some(_) => {}
            }
        }
    }

    for (key, value) in obj {
        let child_path = join_path(path, key);
        if let Some(decl) = properties.and_then(|props| props.get(key)) {
            check_value(decl, value, &child_path, issues);
            continue;
        }
        let reject = match additional {
            Some(extra @ Value::Object(_)) => {
                check_value(extra, value, &child_path, issues);
                false
            }
            Some(Value::Bool(false)) => !open_by_pattern,
            Some(_) => false,
            None => {
                properties.is_some()
                    && !open_by_pattern
                    && !(root && ROOT_META_KEYS.contains(&key.as_str()))
            }
        };
        if reject {
            issues.push(Issue {
                path: child_path,
                message: unknown_property_message(key, properties),
            });
        }
    }
}

fn unknown_property_message(key: &str, properties: Option<&Map<String, Value>>) -> String {
    let names: Vec<&str> = properties
        .map(|props| props.keys().map(String::as_str).collect())
        .unwrap_or_default();
    if let Some(suggestion) = closest_name(key, names.iter().copied()) {
        return format!("unknown property (did you mean '{suggestion}'?)");
    }
    if names.is_empty() {
        return "unknown property (this object accepts no properties)".to_string();
    }
    let mut listed: Vec<&str> = names.iter().copied().take(MAX_LISTED_NAMES).collect();
    listed.sort_unstable();
    let more = if names.len() > MAX_LISTED_NAMES {
        format!(", ... {} more", names.len() - MAX_LISTED_NAMES)
    } else {
        String::new()
    };
    format!(
        "unknown property (valid properties: {}{more})",
        listed.join(", ")
    )
}

fn declared_types(decl: &Map<String, Value>) -> Vec<&str> {
    match decl.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn is_integral(value: &Value) -> bool {
    value
        .as_number()
        .map(|n| {
            n.is_i64()
                || n.is_u64()
                || n.as_f64().is_some_and(|f| f.is_finite() && f.fract() == 0.0)
        })
        .unwrap_or(false)
}

fn type_matches(expected: &str, value: &Value) -> bool {
    match expected {
        "array" => value.is_array(),
        "object" => value.is_object(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => is_integral(value),
        "number" => value.is_number(),
        "null" => value.is_null(),
        _ => true,
    }
}

fn quoted_scalar_hint(types: &[&str], value: &Value) -> &'static str {
    let Some(text) = value.as_str() else {
        return "";
    };
    let trimmed = text.trim();
    if types.contains(&"integer") && trimmed.parse::<i64>().is_ok()
        || types.contains(&"number") && trimmed.parse::<f64>().is_ok()
    {
        return " (send a JSON number, not a quoted string)";
    }
    if types.contains(&"boolean") && matches!(trimmed, "true" | "false") {
        return " (send a JSON boolean, not a quoted string)";
    }
    if (types.contains(&"array") && trimmed.starts_with('['))
        || (types.contains(&"object") && trimmed.starts_with('{'))
    {
        return " (send the JSON value itself, not a string containing JSON)";
    }
    ""
}

fn normalize_enum_text(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| if c == '-' || c == ' ' { '_' } else { c.to_ascii_lowercase() })
        .collect()
}

fn enum_accepts(options: &[Value], value: &Value) -> bool {
    if options.contains(value) {
        return true;
    }
    if let Some(text) = value.as_str() {
        let wanted = normalize_enum_text(text);
        return options
            .iter()
            .filter_map(Value::as_str)
            .any(|option| normalize_enum_text(option) == wanted);
    }
    if let Some(number) = value.as_f64() {
        return options.iter().filter_map(Value::as_f64).any(|o| o == number);
    }
    false
}

fn render_scalar(value: &Value) -> String {
    match value {
        Value::String(s) => format!("'{s}'"),
        other => other.to_string(),
    }
}

fn check_value(decl: &Value, value: &Value, path: &str, issues: &mut Vec<Issue>) {
    let Some(decl) = decl.as_object() else {
        return;
    };
    if has_unsupported_keyword(decl) {
        return;
    }
    let types = declared_types(decl);

    if value.is_null() {
        let nullable = decl
            .get("nullable")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || types.contains(&"null");
        if !nullable && !types.is_empty() {
            issues.push(Issue {
                path: path.to_string(),
                message: format!(
                    "expected {} but got null; omit optional properties instead of sending null",
                    types.join(" or ")
                ),
            });
        }
        return;
    }

    if !types.is_empty() && !types.iter().any(|t| type_matches(t, value)) {
        issues.push(Issue {
            path: path.to_string(),
            message: format!(
                "expected {} but got {}{}",
                types.join(" or "),
                json_type_name(value),
                quoted_scalar_hint(&types, value)
            ),
        });
        return;
    }

    if let Some(options) = decl.get("enum").and_then(Value::as_array) {
        if !options.is_empty() && !enum_accepts(options, value) {
            let listed: Vec<String> = options
                .iter()
                .take(MAX_LISTED_NAMES)
                .map(render_scalar)
                .collect();
            let hint = value
                .as_str()
                .and_then(|text| closest_name(text, options.iter().filter_map(Value::as_str)))
                .map(|suggestion| format!(" (did you mean '{suggestion}'?)"))
                .unwrap_or_default();
            issues.push(Issue {
                path: path.to_string(),
                message: format!(
                    "{} is not one of [{}]{hint}",
                    render_scalar(value),
                    listed.join(", ")
                ),
            });
            return;
        }
    }

    match value {
        Value::Object(map) => {
            let structured = decl.contains_key("properties")
                || decl.contains_key("required")
                || matches!(
                    decl.get("additionalProperties"),
                    Some(Value::Bool(false)) | Some(Value::Object(_))
                );
            if structured {
                check_object(decl, map, path, false, issues);
            }
        }
        Value::Array(items) => {
            if let Some(min) = decl.get("minItems").and_then(Value::as_u64) {
                if (items.len() as u64) < min {
                    issues.push(Issue {
                        path: path.to_string(),
                        message: format!(
                            "expected at least {min} item(s) but got {}",
                            items.len()
                        ),
                    });
                }
            }
            if let Some(max) = decl.get("maxItems").and_then(Value::as_u64) {
                if (items.len() as u64) > max {
                    issues.push(Issue {
                        path: path.to_string(),
                        message: format!("expected at most {max} item(s) but got {}", items.len()),
                    });
                }
            }
            if let Some(item_schema) = decl.get("items").filter(|s| s.is_object()) {
                for (i, item) in items.iter().enumerate() {
                    check_value(item_schema, item, &format!("{path}[{i}]"), issues);
                    if issues.len() > MAX_REPORTED_ISSUES {
                        break;
                    }
                }
            }
        }
        _ => {}
    }
}

fn normalize_name(name: &str) -> String {
    name.chars()
        .filter(|c| *c != '_' && *c != '-' && *c != ' ')
        .flat_map(char::to_lowercase)
        .collect()
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let width = b.len() + 1;
    let mut table = vec![0usize; (a.len() + 1) * width];
    for i in 0..=a.len() {
        table[i * width] = i;
    }
    for (j, cell) in table.iter_mut().enumerate().take(width) {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (table[(i - 1) * width + j] + 1)
                .min(table[i * width + j - 1] + 1)
                .min(table[(i - 1) * width + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(table[(i - 2) * width + j - 2] + 1);
            }
            table[i * width + j] = best;
        }
    }
    table[a.len() * width + b.len()]
}

fn closest_name<'a, I>(target: &str, candidates: I) -> Option<&'a str>
where
    I: IntoIterator<Item = &'a str>,
{
    let wanted = normalize_name(target);
    if wanted.is_empty() {
        return None;
    }
    let mut best: Option<(usize, &'a str)> = None;
    for candidate in candidates {
        let normalized = normalize_name(candidate);
        if normalized.is_empty() {
            continue;
        }
        let long_enough = wanted.chars().count() >= 3 && normalized.chars().count() >= 3;
        let score = if normalized == wanted {
            0
        } else if long_enough && (normalized.starts_with(&wanted) || wanted.starts_with(&normalized)) {
            1
        } else if long_enough && (normalized.ends_with(&wanted) || wanted.ends_with(&normalized)) {
            2
        } else {
            let distance = edit_distance(&wanted, &normalized);
            let limit = (wanted.chars().count().max(normalized.chars().count()) / 3).max(1);
            if distance > limit {
                continue;
            }
            2 + distance
        };
        if best.is_none_or(|(current, _)| score < current) {
            best = Some((score, candidate));
        }
    }
    best.map(|(_, name)| name)
}

fn json_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn schema_excerpt(schema: Option<&Value>) -> Option<String> {
    let schema = schema?;
    let rendered = serde_json::to_string_pretty(schema).ok()?;
    const MAX: usize = 1_600;
    if rendered.len() <= MAX {
        return Some(rendered);
    }
    let mut end = MAX;
    while end > 0 && !rendered.is_char_boundary(end) {
        end -= 1;
    }
    Some(format!("{}\u{2026} (schema truncated)", &rendered[..end]))
}
