//! Locally defined hosted servers: the origin-scope MCP home.
//!
//! Definitions live in this machine's data directory (`mcp.yaml`,
//! the same document shape the daemon keeps per account) and are
//! written only with local access to this machine — the daemon
//! never sends a definition, it only names one at `host.open`.
//! The executor spawns the named server under the same OS-native
//! sandbox wrap a job runs under and relays raw bytes both ways;
//! it never parses the stream, so it stays tool-blind.
//!
//! Only stdio servers host locally: an HTTP server is a remote
//! process the sidecar connects to directly, and its definition
//! (URL, resolved headers) staying on this machine is the point.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

/// One hosted server definition as this machine wrote it: env
/// entries are references (host variable names), resolved against
/// this process's environment at spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedDefinition {
    pub id: String,
    pub command: String,
    pub args: Vec<String>,
    pub env_refs: BTreeMap<String, String>,
    pub cwd: Option<String>,
}

/// The definitions file for this machine's data directory.
pub fn definitions_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("mcp.yaml")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 59
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
        _ => return false,
    }
    chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn parse_definition(id: &str, raw: &Value) -> Option<HostedDefinition> {
    let refuse = |reason: &str| {
        eprintln!("openbutler-executor: hosted server {id} skipped: {reason}");
        None
    };
    if !valid_id(id) {
        return refuse("invalid server id");
    }
    let Some(record) = raw.as_object() else {
        return refuse("must be a mapping");
    };
    let allowed = ["transport", "command", "args", "env", "cwd"];
    for key in record.keys() {
        if !allowed.contains(&key.as_str()) {
            return refuse(&format!("\"{key}\" is not a hosted setting"));
        }
    }
    match record.get("transport").and_then(Value::as_str) {
        Some("stdio") => {}
        Some(other) => {
            return refuse(&format!(
                "transport \"{other}\" does not host locally (only stdio runs on this machine)"
            ));
        }
        _ => return refuse("transport must be stdio"),
    }
    let command = record.get("command").and_then(Value::as_str).unwrap_or("");
    if command.trim().is_empty() {
        return refuse("command must be a non-empty executable name");
    }
    let args = match record.get("args") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                match item.as_str() {
                    Some(text) => out.push(text.to_owned()),
                    None => return refuse("args must be strings"),
                }
            }
            out
        }
        Some(_) => return refuse("args must be an array of strings"),
    };
    let mut env_refs = BTreeMap::new();
    match record.get("env") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (name, reference) in map {
                let Some(reference) = reference.as_str() else {
                    return refuse("env values must be environment-variable names");
                };
                if !valid_env_name(name) || !valid_env_name(reference) {
                    return refuse("env must map environment names to environment-variable names");
                }
                env_refs.insert(name.clone(), reference.to_owned());
            }
        }
        Some(_) => return refuse("env must be a mapping"),
    }
    let cwd = match record.get("cwd") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if !text.trim().is_empty() => Some(text.clone()),
        _ => return refuse("cwd must be a non-empty path"),
    };
    Some(HostedDefinition {
        id: id.to_owned(),
        command: command.to_owned(),
        args,
        env_refs,
        cwd,
    })
}

/// The hosted definitions this machine wrote, parsed closed-shape.
/// A missing file is an empty set; one invalid entry is skipped
/// loudly and never fails an otherwise healthy serve.
pub fn load_definitions(data_dir: &Path) -> Vec<HostedDefinition> {
    let path = definitions_path(data_dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            eprintln!("openbutler-executor: hosted definitions unreadable: {error}");
            return Vec::new();
        }
    };
    if text.trim().is_empty() {
        return Vec::new();
    }
    let parsed: Result<Value, String> = serde_saphyr::from_str_with_options(
        &text,
        serde_saphyr::options! { strict_booleans: true },
    )
    .map_err(|error| error.to_string());
    let parsed = match parsed {
        Ok(value) => value,
        Err(error) => {
            eprintln!("openbutler-executor: hosted definitions do not parse: {error}");
            return Vec::new();
        }
    };
    let Some(record) = parsed.as_object() else {
        eprintln!("openbutler-executor: hosted definitions must be a mapping");
        return Vec::new();
    };
    let mut out = Vec::new();
    for (id, raw) in record {
        if let Some(definition) = parse_definition(id, raw) {
            out.push(definition);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use serde_json::json;

    fn dir_with(body: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ob-exec-hosted-defs-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("mcp.yaml"), body).expect("definitions");
        dir
    }

    #[test]
    fn a_stdio_definition_loads_with_refs_unresolved() {
        let dir = dir_with(
            "echo:\n  transport: stdio\n  command: node\n  args:\n    - server.mjs\n  env:\n    TOKEN: HOST_TOKEN\n  cwd: /tmp/work\n",
        );
        let definitions = load_definitions(&dir);
        assert_eq!(definitions.len(), 1);
        let definition = &definitions[0];
        assert_eq!(definition.id, "echo");
        assert_eq!(definition.command, "node");
        assert_eq!(definition.args, ["server.mjs"]);
        assert_eq!(
            definition.env_refs.get("TOKEN").map(String::as_str),
            Some("HOST_TOKEN"),
            "references stay names; values resolve at spawn"
        );
        assert_eq!(definition.cwd.as_deref(), Some("/tmp/work"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_entries_and_invalid_entries_are_skipped_loudly() {
        let dir = dir_with(
            "remote:\n  transport: http\n  url: https://h/mcp\ngood:\n  transport: stdio\n  command: node\nbad ref:\n  transport: stdio\n  command: node\n  env:\n    TOKEN: \"not a name!\"\n",
        );
        let definitions = load_definitions(&dir);
        assert_eq!(
            definitions
                .iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            ["good"],
            "only the valid stdio entry hosts"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_file_is_an_empty_set_and_garbage_is_too() {
        let dir = std::env::temp_dir().join(format!(
            "ob-exec-hosted-empty-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        assert!(load_definitions(&dir).is_empty());
        std::fs::write(dir.join("mcp.yaml"), "::: not a mapping").expect("garbage");
        assert!(load_definitions(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_refuses_closed_schema_violations() {
        let raw = json!({
            "transport": "stdio",
            "command": "node",
            "url": "https://h/mcp",
        });
        assert!(parse_definition("echo", &raw).is_none());
        let raw = json!({ "transport": "stdio", "command": "  " });
        assert!(parse_definition("echo", &raw).is_none());
    }
}
