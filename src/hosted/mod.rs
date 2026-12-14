//! Hosted sessions: the relay registry between the daemon's
//! `host.*` frames and this machine's locally defined servers.
//! One entry per live session; closing (or a disconnect, which
//! closes all) flips the stop flag and drops the input sender,
//! and the session task kills the tree and answers `host.closed`.

pub(crate) mod definitions;
pub(crate) mod process;
pub(crate) mod verbs;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use openbutler_protocol::envelope::DaemonRequest;
use openbutler_protocol::job::{HostOpen, HostedServerInfo};
use serde::Serialize;
use tokio::sync::mpsc;

use definitions::{HostedDefinition, HostedKind, load_definitions};
use process::{InputSender, spawn_hosted};

/// One live hosted session: how to feed it and how to stop it.
struct SessionEntry {
    input: InputSender,
    stop: Arc<AtomicBool>,
}

/// The hosted sessions of one serve: definitions reload at every
/// subscribe (a definitions change lands on the next dial without
/// a restart; live sessions keep the processes they spawned with)
/// and the live processes keyed by relay session id.
pub(crate) struct HostedSessions {
    definitions: RwLock<Vec<HostedDefinition>>,
    inner: Mutex<HashMap<String, SessionEntry>>,
}

impl HostedSessions {
    /// Loads this machine's definitions and starts with no sessions.
    pub fn load(data_dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            definitions: RwLock::new(load_definitions(data_dir)),
            inner: Mutex::new(HashMap::new()),
        })
    }

    /// Re-reads the definitions file and answers what subscribe
    /// reports, so a writer on this machine takes effect at the
    /// next dial without restarting the serve.
    pub fn reload(&self, data_dir: &Path) -> Vec<HostedServerInfo> {
        let fresh = load_definitions(data_dir);
        *self
            .definitions
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = fresh;
        self.infos()
    }

    /// What subscribe reports: ids and transports only.
    pub fn infos(&self) -> Vec<HostedServerInfo> {
        self.definitions
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .map(|definition| HostedServerInfo {
                id: definition.id.clone(),
                transport: definition.transport().to_owned(),
                config_hash: definitions::config_hash(definition),
                url: definition.url().map(str::to_owned),
            })
            .collect()
    }

    /// Opens (or replaces) one session: resolves the definition,
    /// confines the working directory to the workspace root, and
    /// spawns under the sandbox wrap. Answers the boundary word
    /// the spawn actually ran under.
    pub async fn open(
        &self,
        open: &HostOpen,
        out_tx: &mpsc::Sender<Vec<u8>>,
        version: u32,
    ) -> Result<String, String> {
        let definition = {
            let definitions = self
                .definitions
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            definitions.iter().find(|d| d.id == open.server_id).cloned()
        };
        let Some(definition) = definition else {
            return Err(format!(
                "Unknown hosted server \"{}\" on this machine.",
                open.server_id
            ));
        };
        // HTTP definitions dial an address; the workspace root
        // scopes the session (the daemon's reuse key) but nothing
        // is spawned into it, so it is not resolved here.
        if matches!(definition.kind, HostedKind::Http { .. }) {
            self.close(&open.session_id);
            let spawned = spawn_hosted(
                &definition,
                Path::new(&open.workspace_root),
                Path::new(&open.workspace_root),
                &open.session_id,
                out_tx,
                version,
            )
            .await?;
            let boundary = spawned.boundary.to_owned();
            self.inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(
                    open.session_id.clone(),
                    SessionEntry {
                        input: spawned.input,
                        stop: spawned.stop,
                    },
                );
            return Ok(boundary);
        }
        let root = match std::fs::canonicalize(&open.workspace_root) {
            Ok(root) if root.is_dir() => root,
            _ => {
                return Err("The workspace root does not exist on this machine.".to_owned());
            }
        };
        let HostedKind::Stdio { cwd: def_cwd, .. } = &definition.kind else {
            unreachable!("http definitions returned above");
        };
        let cwd_path = match def_cwd {
            Some(cwd) if !cwd.is_empty() => {
                let path = Path::new(cwd);
                if path.is_absolute() {
                    path.to_path_buf()
                } else {
                    root.join(path)
                }
            }
            _ => root.clone(),
        };
        let cwd = match std::fs::canonicalize(&cwd_path) {
            Ok(dir) if dir.is_dir() => dir,
            _ => {
                return Err("The working directory does not exist on this machine.".to_owned());
            }
        };
        if !cwd.starts_with(&root) {
            return Err("The working directory is outside the workspace.".to_owned());
        }
        // One live process per session id: a reopen ends the last.
        self.close(&open.session_id);
        let spawned =
            spawn_hosted(&definition, &root, &cwd, &open.session_id, out_tx, version).await?;
        let boundary = spawned.boundary.to_owned();
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                open.session_id.clone(),
                SessionEntry {
                    input: spawned.input,
                    stop: spawned.stop,
                },
            );
        Ok(boundary)
    }

    /// Forwards stdin bytes to one live session.
    pub fn input(&self, session_id: &str, bytes: Vec<u8>) -> Result<(), String> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(entry) = guard.get(session_id) else {
            return Err(format!("Unknown hosted session \"{session_id}\"."));
        };
        entry.input.send(bytes)
    }

    /// Ends one session: the stop flag kills the tree in its task,
    /// and dropping the entry drops the input sender with it.
    pub fn close(&self, session_id: &str) {
        let entry = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(session_id);
        if let Some(entry) = entry {
            entry.stop.store(true, Ordering::SeqCst);
        }
    }

    /// Ends every session — the connection that carried them is gone.
    pub fn close_all(&self) {
        let entries: Vec<SessionEntry> = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        for entry in entries {
            entry.stop.store(true, Ordering::SeqCst);
        }
    }
}

/// One relay frame as the wire spells it (camelCase payload
/// flattened into the envelope, newline-delimited, stamped with
/// the negotiated executor-door version).
pub(super) fn host_frame<T: Serialize>(
    action: &str,
    payload: &T,
    version: u32,
    envelope_id: &str,
) -> Option<Vec<u8>> {
    let value = serde_json::to_value(payload).ok()?;
    let mut frame = DaemonRequest::new(envelope_id, action);
    frame.version = version;
    frame.payload = value.as_object()?.clone();
    let mut bytes = serde_json::to_vec(&frame).ok()?;
    bytes.push(b'\n');
    Some(bytes)
}
