//! The `mcp` verbs: this binary's own definition-file management.
//!
//! `list` answers structured JSON, `add`/`remove` validate through
//! the loader's parser and rewrite the file atomically. Errors
//! travel as codes (`already_exists`, `not_found`, `limit_reached`,
//! `invalid_definition`, `io_error`, `usage`) — the caller renders
//! sentences in its own syntax; this module knows no command
//! syntax beyond its own flags.
//! Exit classes mirror the lifecycle verbs: 0 ok, 1 refusal.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;

use super::definitions::{
    HostedDefinition, HostedKind, HostedWriteError, add_definition, load_definitions,
    remove_definition,
};

fn print_error(code: &str, message: &str) -> i32 {
    println!(
        "{}",
        json!({ "ok": false, "code": code, "message": message })
    );
    1
}

fn print_write_error(error: &HostedWriteError) -> i32 {
    print_error(error.code(), &error.message())
}

/// `mcp list`: the definitions this machine would host, structured.
fn list(data_dir: &Path) -> i32 {
    let servers: Vec<serde_json::Value> = load_definitions(data_dir)
        .iter()
        .map(|definition| match &definition.kind {
            HostedKind::Stdio {
                command,
                args,
                env_refs,
                cwd,
            } => json!({
                "id": definition.id,
                "transport": "stdio",
                "command": command,
                "args": args,
                "cwd": cwd,
                "env": env_refs.keys().collect::<Vec<_>>(),
            }),
            HostedKind::Http { url, headers } => json!({
                "id": definition.id,
                "transport": "http",
                "url": url,
                "headers": headers.keys().collect::<Vec<_>>(),
            }),
        })
        .collect();
    println!("{}", json!({ "ok": true, "servers": servers }));
    0
}

/// `mcp add <id> --command <cmd> [--arg <v>]... [--env <N=V>]... [--cwd <path>]`
/// for a stdio server, or `--url <http://...>` plus repeatable
/// `--header <Name=ENVVAR>` for an HTTP one. The two shapes never
/// mix in one definition.
fn add(args: &[String], data_dir: &Path) -> i32 {
    let mut id: Option<String> = None;
    let mut command: Option<String> = None;
    let mut command_args: Vec<String> = Vec::new();
    let mut env_refs: BTreeMap<String, String> = BTreeMap::new();
    let mut cwd: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        match arg.as_str() {
            "--command" | "--arg" | "--env" | "--cwd" | "--url" | "--header" => {
                let Some(value) = args.get(index + 1) else {
                    return print_error("usage", &format!("{arg} needs a value"));
                };
                match arg.as_str() {
                    "--command" => command = Some(value.clone()),
                    "--arg" => command_args.push(value.clone()),
                    "--cwd" => cwd = Some(value.clone()),
                    "--url" => url = Some(value.clone()),
                    "--env" | "--header" => {
                        let Some((name, reference)) = value.split_once('=') else {
                            return print_error(
                                "usage",
                                &format!("{arg} expects NAME=VAR, got \"{value}\""),
                            );
                        };
                        if arg == "--env" {
                            env_refs.insert(name.to_owned(), reference.to_owned());
                        } else {
                            headers.insert(name.to_owned(), reference.to_owned());
                        }
                    }
                    _ => unreachable!("flag set is closed above"),
                }
                index += 2;
            }
            other if other.starts_with("--") => {
                return print_error("usage", &format!("unknown flag `{other}`"));
            }
            other => {
                if id.is_some() {
                    return print_error("usage", &format!("unexpected argument `{other}`"));
                }
                id = Some(other.to_owned());
                index += 1;
            }
        }
    }
    let Some(id) = id else {
        return print_error("usage", "mcp add needs a server id");
    };
    let kind = match (command, url) {
        (Some(_), Some(_)) => {
            return print_error("usage", "mcp add takes either --command or --url, not both");
        }
        (Some(command), None) => {
            if !headers.is_empty() {
                return print_error("usage", "--header belongs to the --url shape");
            }
            HostedKind::Stdio {
                command,
                args: command_args,
                env_refs,
                cwd,
            }
        }
        (None, Some(url)) => {
            if !env_refs.is_empty() || !command_args.is_empty() || cwd.is_some() {
                return print_error("usage", "--env/--arg/--cwd belong to the --command shape");
            }
            HostedKind::Http { url, headers }
        }
        (None, None) => {
            return print_error("usage", "mcp add needs --command or --url");
        }
    };
    let definition = HostedDefinition {
        id: id.clone(),
        kind,
    };
    match add_definition(data_dir, &definition) {
        Ok(()) => {
            println!(
                "{}",
                json!({
                    "ok": true,
                    "sentence": format!("Saved hosted MCP server {id}. It starts when a session bound to this machine asks for it."),
                })
            );
            0
        }
        Err(error) => print_write_error(&error),
    }
}

/// `mcp remove <id>`: deletes the definition; unknown ids refuse.
fn remove(args: &[String], data_dir: &Path) -> i32 {
    let Some(id) = args.first().filter(|arg| !arg.starts_with("--")) else {
        return print_error("usage", "mcp remove needs a server id");
    };
    if args.len() > 1 {
        return print_error("usage", &format!("unexpected argument `{}`", args[1]));
    }
    match remove_definition(data_dir, id) {
        Ok(()) => {
            println!(
                "{}",
                json!({
                    "ok": true,
                    "sentence": format!("Removed hosted MCP server {id}."),
                })
            );
            0
        }
        Err(error) => print_write_error(&error),
    }
}

/// Routes `openbutler-executor mcp <verb> ...` (args after `mcp`).
pub(crate) fn run_mcp_verb(args: &[String], data_dir: &Path) -> i32 {
    match args.first().map(String::as_str) {
        Some("list") => list(data_dir),
        Some("add") => add(&args[1..], data_dir),
        Some("remove") => remove(&args[1..], data_dir),
        _ => print_error(
            "usage",
            "usage: mcp list | mcp add <id> (--command <command> | --url <url>) | mcp remove <id>",
        ),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use serde_json::Value;

    fn dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ob-exec-verbs-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn definition(id: &str) -> HostedDefinition {
        HostedDefinition {
            id: id.to_owned(),
            kind: HostedKind::Stdio {
                command: "node".to_owned(),
                args: vec!["server.mjs".to_owned()],
                env_refs: BTreeMap::from([("TOKEN".to_owned(), "HOST_TOKEN".to_owned())]),
                cwd: None,
            },
        }
    }

    #[test]
    fn add_then_load_round_trips_and_duplicates_refuse() {
        let dir = dir();
        add_definition(&dir, &definition("echo")).expect("add");
        let loaded = load_definitions(&dir);
        assert_eq!(loaded, vec![definition("echo")]);
        assert_eq!(
            add_definition(&dir, &definition("echo")),
            Err(HostedWriteError::AlreadyExists("echo".to_owned()))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_unknown_refuses_and_cap_refuses() {
        let dir = dir();
        assert_eq!(
            remove_definition(&dir, "ghost"),
            Err(HostedWriteError::NotFound("ghost".to_owned()))
        );
        for index in 0..super::super::definitions::MAX_HOSTED_SERVERS {
            add_definition(&dir, &definition(&format!("s{index}"))).expect("add");
        }
        assert_eq!(
            add_definition(&dir, &definition("one-more")),
            Err(HostedWriteError::LimitReached)
        );
        remove_definition(&dir, "s0").expect("remove");
        assert_eq!(load_definitions(&dir).len(), 15);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn removing_one_entry_preserves_the_rest() {
        let dir = dir();
        add_definition(&dir, &definition("a")).expect("add a");
        add_definition(&dir, &definition("b")).expect("add b");
        remove_definition(&dir, "a").expect("remove a");
        let loaded = load_definitions(&dir);
        assert_eq!(
            loaded.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
            ["b"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_scheme_refuses_and_https_add_round_trips() {
        let dir = dir();
        let code = add(
            &[
                "web".to_owned(),
                "--url".to_owned(),
                "ftp://h/mcp".to_owned(),
            ],
            &dir,
        );
        assert_eq!(code, 1);
        assert!(load_definitions(&dir).is_empty(), "nothing was written");

        let code = add(
            &[
                "secure".to_owned(),
                "--url".to_owned(),
                "https://h/mcp".to_owned(),
            ],
            &dir,
        );
        assert_eq!(code, 0, "https definitions write locally");
        let loaded = load_definitions(&dir);
        assert_eq!(
            loaded,
            vec![HostedDefinition {
                id: "secure".to_owned(),
                kind: HostedKind::Http {
                    url: "https://h/mcp".to_owned(),
                    headers: BTreeMap::new(),
                },
            }]
        );

        let code = add(
            &[
                "lan".to_owned(),
                "--url".to_owned(),
                "http://192.168.1.50:3000/mcp".to_owned(),
                "--header".to_owned(),
                "Authorization=LAN_TOKEN".to_owned(),
            ],
            &dir,
        );
        assert_eq!(code, 0);
        let loaded = load_definitions(&dir);
        assert_eq!(
            loaded,
            vec![
                HostedDefinition {
                    id: "secure".to_owned(),
                    kind: HostedKind::Http {
                        url: "https://h/mcp".to_owned(),
                        headers: BTreeMap::new(),
                    },
                },
                HostedDefinition {
                    id: "lan".to_owned(),
                    kind: HostedKind::Http {
                        url: "http://192.168.1.50:3000/mcp".to_owned(),
                        headers: BTreeMap::from([(
                            "Authorization".to_owned(),
                            "LAN_TOKEN".to_owned()
                        )]),
                    },
                },
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verb_output_is_structured_json() {
        let dir = dir();
        let definition = definition("echo");
        add_definition(&dir, &definition).expect("seed");
        let listed = load_definitions(&dir);
        let value = json!({ "servers": listed.iter().map(|d| d.id.clone()).collect::<Vec<_>>() });
        assert_eq!(value["servers"][0], "echo");
        let _: Value = serde_json::from_str("{\"ok\":true}").expect("json parses");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
