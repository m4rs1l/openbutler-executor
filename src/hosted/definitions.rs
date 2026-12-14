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

/// The content hash subscribe reports for one definition: the
/// daemon reuses a hosted session only while this matches, so a
/// rewritten definition closes and reopens its session on the
/// next dial instead of silently serving the old process.
pub fn config_hash(definition: &HostedDefinition) -> String {
    use sha2::{Digest, Sha256};
    let text = serde_json::to_string(&definition_value(definition))
        .unwrap_or_else(|_| definition.id.clone());
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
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

/// Servers one machine may host; the daemon's per-account cap,
/// mirrored so neither store looks unbounded beside the other.
pub const MAX_HOSTED_SERVERS: usize = 16;

/// Why a definitions write refused. The wire name is the code a
/// caller renders its own sentence from — this module never
/// composes user-facing text beyond the message, and never knows
/// any caller's command syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostedWriteError {
    /// An HTTP-family server was offered for local hosting: only
    /// processes this machine spawns belong in this file.
    HttpNotSupported,
    /// The candidate definition (or the file) failed the same
    /// closed-schema parse the loader applies at serve time.
    Invalid(String),
    /// The id is already defined on this machine.
    AlreadyExists(String),
    /// No definition carries the id being removed.
    NotFound(String),
    /// The per-machine cap is reached.
    LimitReached,
    /// The file could not be read or written.
    Io(String),
}

impl HostedWriteError {
    /// The stable machine-readable code for this refusal.
    pub fn code(&self) -> &'static str {
        match self {
            Self::HttpNotSupported => "http_not_supported_here",
            Self::Invalid(_) => "invalid_definition",
            Self::AlreadyExists(_) => "already_exists",
            Self::NotFound(_) => "not_found",
            Self::LimitReached => "limit_reached",
            Self::Io(_) => "io_error",
        }
    }

    /// The factual message behind the code (no caller syntax in it).
    pub fn message(&self) -> String {
        match self {
            Self::HttpNotSupported => {
                "only stdio servers host locally; HTTP servers are remote processes".to_owned()
            }
            Self::Invalid(reason) => reason.clone(),
            Self::AlreadyExists(id) => format!("hosted server \"{id}\" is already defined"),
            Self::NotFound(id) => {
                format!("hosted server \"{id}\" is not defined on this machine")
            }
            Self::LimitReached => {
                format!("this machine hosts at most {MAX_HOSTED_SERVERS} MCP servers")
            }
            Self::Io(reason) => reason.clone(),
        }
    }
}

/// The definitions document as a YAML value map: existing entries
/// this build does not understand ride along untouched on a
/// rewrite, so a hand edit ahead of this binary is never dropped
/// by an unrelated add.
fn load_document(data_dir: &Path) -> Result<serde_json::Map<String, Value>, HostedWriteError> {
    let path = definitions_path(data_dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(serde_json::Map::new());
        }
        Err(error) => return Err(HostedWriteError::Io(error.to_string())),
    };
    if text.trim().is_empty() {
        return Ok(serde_json::Map::new());
    }
    let parsed: Value = serde_saphyr::from_str_with_options(
        &text,
        serde_saphyr::options! { strict_booleans: true },
    )
    .map_err(|error| {
        HostedWriteError::Invalid(format!("definitions file does not parse: {error}"))
    })?;
    match parsed {
        Value::Object(map) => Ok(map),
        Value::Null => Ok(serde_json::Map::new()),
        _ => Err(HostedWriteError::Invalid(
            "definitions file must be a mapping".to_owned(),
        )),
    }
}

fn save_document(
    data_dir: &Path,
    document: &serde_json::Map<String, Value>,
) -> Result<(), HostedWriteError> {
    std::fs::create_dir_all(data_dir).map_err(|error| HostedWriteError::Io(error.to_string()))?;
    let text = serde_saphyr::to_string_with_options(
        &Value::Object(document.clone()),
        serde_saphyr::ser_options! {
            indent_step: 2,
            folded_wrap_chars: 120,
        },
    )
    .map_err(|error| HostedWriteError::Io(error.to_string()))?;
    let staging = definitions_path(data_dir).with_extension("yaml.tmp");
    std::fs::write(&staging, text).map_err(|error| HostedWriteError::Io(error.to_string()))?;
    std::fs::rename(&staging, definitions_path(data_dir))
        .map_err(|error| HostedWriteError::Io(error.to_string()))
}

/// The wire value one definition writes as — the exact shape
/// [`parse_definition`] reads back.
fn definition_value(definition: &HostedDefinition) -> Value {
    let mut record = serde_json::Map::new();
    record.insert("transport".to_owned(), Value::String("stdio".to_owned()));
    record.insert(
        "command".to_owned(),
        Value::String(definition.command.clone()),
    );
    record.insert(
        "args".to_owned(),
        Value::Array(definition.args.iter().cloned().map(Value::String).collect()),
    );
    record.insert(
        "env".to_owned(),
        Value::Object(
            definition
                .env_refs
                .iter()
                .map(|(name, reference)| (name.clone(), Value::String(reference.clone())))
                .collect(),
        ),
    );
    if let Some(cwd) = &definition.cwd {
        record.insert("cwd".to_owned(), Value::String(cwd.clone()));
    }
    Value::Object(record)
}

/// Adds one definition through the loader's own validation and
/// rewrites the file atomically. Existing entries ride along.
pub fn add_definition(
    data_dir: &Path,
    definition: &HostedDefinition,
) -> Result<(), HostedWriteError> {
    let value = definition_value(definition);
    // The write path validates through the read path's parser, so
    // a definition that could not load at serve time can never be
    // written here either.
    if parse_definition(&definition.id, &value).is_none() {
        return Err(HostedWriteError::Invalid(format!(
            "hosted server \"{}\" does not pass this machine's definition rules",
            definition.id
        )));
    }
    let mut document = load_document(data_dir)?;
    if document.contains_key(&definition.id) {
        return Err(HostedWriteError::AlreadyExists(definition.id.clone()));
    }
    if document.len() >= MAX_HOSTED_SERVERS {
        return Err(HostedWriteError::LimitReached);
    }
    document.insert(definition.id.clone(), value);
    save_document(data_dir, &document)
}

/// Removes one definition; an unknown id is a refusal, not a
/// silent success.
pub fn remove_definition(data_dir: &Path, id: &str) -> Result<(), HostedWriteError> {
    let mut document = load_document(data_dir)?;
    if document.remove(id).is_none() {
        return Err(HostedWriteError::NotFound(id.to_owned()));
    }
    save_document(data_dir, &document)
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
