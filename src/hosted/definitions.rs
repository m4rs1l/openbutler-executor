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
//! A stdio server hosts as a spawned process under the sandbox
//! wrap. An HTTP server hosts as a dialed endpoint: this machine
//! connects to the definition's address and relays raw bytes, the
//! sidecar speaks HTTP over the tunnel, and header values resolve
//! here — never on the daemon host.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

/// One hosted server definition as this machine wrote it. Env and
/// header entries are references (host variable names), resolved
/// against this process's environment when a session opens —
/// values never travel in the definition itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedDefinition {
    pub id: String,
    pub kind: HostedKind,
}

/// How one hosted server runs on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostedKind {
    /// Spawned as a process under the sandbox wrap; framed bytes
    /// ride its stdin/stdout.
    Stdio {
        command: String,
        args: Vec<String>,
        env_refs: BTreeMap<String, String>,
        cwd: Option<String>,
    },
    /// Dialed as a TCP endpoint: the executor connects to `url`'s
    /// authority and relays raw bytes; the sidecar speaks HTTP
    /// over the tunnel and this machine injects the resolved
    /// `headers` (name -> environment variable name) into each
    /// request head locally.
    Http {
        url: String,
        headers: BTreeMap<String, String>,
    },
}

impl HostedDefinition {
    /// The wire transport word subscribe reports.
    pub fn transport(&self) -> &'static str {
        match &self.kind {
            HostedKind::Stdio { .. } => "stdio",
            HostedKind::Http { .. } => "http",
        }
    }

    /// The dial address of an HTTP definition, when it is one.
    pub fn url(&self) -> Option<&str> {
        match &self.kind {
            HostedKind::Stdio { .. } => None,
            HostedKind::Http { url, .. } => Some(url.as_str()),
        }
    }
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

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(character)
        })
}

/// The authority (host:port) an http:// URL dials on this machine:
/// the segment between the scheme and the first path separator.
/// Returns None for anything that is not a plain http:// address
/// with a non-empty authority.
fn http_authority(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let authority = rest.split('/').next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    if authority.is_empty() {
        return None;
    }
    // Port, when present, must be numeric and in range.
    let host_port = if let Some(rest) = authority.strip_prefix('[') {
        // IPv6 literal: [addr]:port or [addr]
        let close = rest.find(']')?;
        match rest[close + 1..].strip_prefix(':') {
            Some(port) => {
                if !valid_port(port) {
                    return None;
                }
            }
            None if !rest[close + 1..].is_empty() => return None,
            _ => {}
        }
        &authority[..authority.find(']').unwrap_or(0) + 1]
    } else if let Some((_, port)) = authority.rsplit_once(':') {
        if !valid_port(port) {
            return None;
        }
        authority
    } else {
        authority
    };
    if host_port.is_empty() || host_port.eq_ignore_ascii_case("[]") {
        return None;
    }
    Some(authority.to_owned())
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port
            .parse::<u32>()
            .is_ok_and(|value| (1..=65535).contains(&value))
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
    let closed = |allowed: &[&str]| -> Option<()> {
        for key in record.keys() {
            if !allowed.contains(&key.as_str()) {
                eprintln!(
                    "openbutler-executor: hosted server {id} skipped: \"{key}\" is not a hosted setting"
                );
                return None;
            }
        }
        Some(())
    };
    match record.get("transport").and_then(Value::as_str) {
        Some("stdio") => {
            closed(&["transport", "command", "args", "env", "cwd"])?;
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
                            return refuse(
                                "env must map environment names to environment-variable names",
                            );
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
                kind: HostedKind::Stdio {
                    command: command.to_owned(),
                    args,
                    env_refs,
                    cwd,
                },
            })
        }
        Some("http") => {
            closed(&["transport", "url", "headers"])?;
            let url = record.get("url").and_then(Value::as_str).unwrap_or("");
            if http_authority(url).is_none() {
                return refuse(
                    "url must be an http:// or https:// address with a host on this machine",
                );
            }
            let mut headers = BTreeMap::new();
            match record.get("headers") {
                None | Some(Value::Null) => {}
                Some(Value::Object(map)) => {
                    for (name, reference) in map {
                        let Some(reference) = reference.as_str() else {
                            return refuse("header values must be environment-variable names");
                        };
                        if !valid_header_name(name) || !valid_env_name(reference) {
                            return refuse(
                                "headers must map header names to environment-variable names",
                            );
                        }
                        headers.insert(name.clone(), reference.to_owned());
                    }
                }
                Some(_) => return refuse("headers must be a mapping"),
            }
            Some(HostedDefinition {
                id: id.to_owned(),
                kind: HostedKind::Http {
                    url: url.to_owned(),
                    headers,
                },
            })
        }
        Some(other) => refuse(&format!(
            "transport \"{other}\" does not host locally (only stdio and http run on this machine)"
        )),
        _ => refuse("transport must be stdio or http"),
    }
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
    match &definition.kind {
        HostedKind::Stdio {
            command,
            args,
            env_refs,
            cwd,
        } => {
            record.insert("transport".to_owned(), Value::String("stdio".to_owned()));
            record.insert("command".to_owned(), Value::String(command.clone()));
            record.insert(
                "args".to_owned(),
                Value::Array(args.iter().cloned().map(Value::String).collect()),
            );
            record.insert(
                "env".to_owned(),
                Value::Object(
                    env_refs
                        .iter()
                        .map(|(name, reference)| (name.clone(), Value::String(reference.clone())))
                        .collect(),
                ),
            );
            if let Some(cwd) = cwd {
                record.insert("cwd".to_owned(), Value::String(cwd.clone()));
            }
        }
        HostedKind::Http { url, headers } => {
            record.insert("transport".to_owned(), Value::String("http".to_owned()));
            record.insert("url".to_owned(), Value::String(url.clone()));
            if !headers.is_empty() {
                record.insert(
                    "headers".to_owned(),
                    Value::Object(
                        headers
                            .iter()
                            .map(|(name, reference)| {
                                (name.clone(), Value::String(reference.clone()))
                            })
                            .collect(),
                    ),
                );
            }
        }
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
        let HostedKind::Stdio {
            command,
            args,
            env_refs,
            cwd,
        } = &definition.kind
        else {
            panic!("stdio kind");
        };
        assert_eq!(command, "node");
        assert_eq!(
            args.iter().map(String::as_str).collect::<Vec<_>>(),
            ["server.mjs"]
        );
        assert_eq!(
            env_refs.get("TOKEN").map(String::as_str),
            Some("HOST_TOKEN"),
            "references stay names; values resolve at spawn"
        );
        assert_eq!(cwd.as_deref(), Some("/tmp/work"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_entries_and_invalid_entries_are_skipped_loudly() {
        let dir = dir_with(
            "remote:\n  transport: http\n  url: ftp://h/mcp\ngood:\n  transport: stdio\n  command: node\nbad ref:\n  transport: stdio\n  command: node\n  env:\n    TOKEN: \"not a name!\"\n",
        );
        let definitions = load_definitions(&dir);
        assert_eq!(
            definitions
                .iter()
                .map(|d| d.id.as_str())
                .collect::<Vec<_>>(),
            ["good"],
            "only the valid stdio entry hosts; a non-http scheme refuses"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_http_definition_loads_with_header_refs_and_https_loads_too() {
        let dir = dir_with(
            "lan:\n  transport: http\n  url: http://192.168.1.50:3000/mcp\n  headers:\n    Authorization: LAN_TOKEN\nsecure:\n  transport: http\n  url: https://h/mcp\nbad:\n  transport: http\n  url: ftp://h/mcp\n",
        );
        let definitions = load_definitions(&dir);
        assert_eq!(
            definitions.len(),
            2,
            "http and https host locally; other schemes refuse"
        );
        assert_eq!(definitions[1].id, "secure");
        let HostedKind::Http { url, headers } = &definitions[0].kind else {
            panic!("http kind");
        };
        assert_eq!(url, "http://192.168.1.50:3000/mcp");
        assert_eq!(
            headers.get("Authorization").map(String::as_str),
            Some("LAN_TOKEN"),
            "header values stay env references, resolved at connect"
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
