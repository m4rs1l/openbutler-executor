//! Opening the door: the registered target's WebSocket when one
//! exists, the local pipe otherwise.

use std::path::Path;

use super::transport::Door;

/// The door this machine dials: the registered target's WebSocket
/// when one exists, the local pipe otherwise.
pub(super) async fn dial_door(data_dir: &Path) -> Result<Door, String> {
    let unreachable = "The OpenButler daemon is not reachable from this machine.";
    let target_path = data_dir.join("backend.json");
    if target_path.exists() {
        let text = std::fs::read_to_string(&target_path)
            .map_err(|error| format!("the registered target: {error}"))?;
        let target: openbutler_protocol::backend::BackendTarget = serde_json::from_str(&text)
            .map_err(|error| format!("the registered target: {error}"))?;
        let url = format!("ws://{}:{}/ws", target.host, target.port);
        let connected = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tokio_tungstenite::connect_async(&url),
        )
        .await
        .map_err(|_| unreachable.to_owned())?
        .map_err(|_| unreachable.to_owned())?;
        return Ok(Door::Ws(Box::new(connected.0)));
    }
    let endpoint = openbutler_protocol::endpoint::endpoint_for(data_dir);
    let name = endpoint.socket_name();
    // The daemon may be mid-restart: a short retry covers the gap
    // without hanging an unattended executor.
    #[cfg(windows)]
    {
        for _ in 0..15 {
            match tokio::net::windows::named_pipe::ClientOptions::new().open(&name) {
                Ok(client) => return Ok(Door::Pipe(Box::new(client))),
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
            }
        }
        Err(unreachable.to_owned())
    }
    #[cfg(unix)]
    {
        for _ in 0..15 {
            match tokio::net::UnixStream::connect(&name).await {
                Ok(stream) => return Ok(Door::Pipe(Box::new(stream))),
                Err(_) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
            }
        }
        Err(unreachable.to_owned())
    }
}
