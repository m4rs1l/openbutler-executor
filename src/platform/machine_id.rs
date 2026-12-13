//! The install's machine identity: 32 hex characters recorded
//! in `machine.json`, created on first use and stable for the
//! life of the install — the origin id workspace records carry.

use std::path::Path;

/// The install's machine identity: 32 hex characters recorded in
/// `machine.json`, created on first use and stable for the life of
/// the install — the origin id workspace records carry. A corrupt
/// file is regenerated and the old bytes survive as
/// `machine.json.bak`.
pub fn machine_id(data_dir: &Path) -> String {
    fn read_valid(path: &Path) -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str::<serde_json::Value>(&text)
            .ok()?
            .get("id")?
            .as_str()
            .map(str::to_owned)
            .filter(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
    }
    let path = data_dir.join("machine.json");
    if let Some(id) = read_valid(&path) {
        return id;
    }
    let _ = std::fs::create_dir_all(data_dir);
    let ours = uuid::Uuid::new_v4().simple().to_string();
    let payload = serde_json::json!({ "id": ours }).to_string();
    // Claim by exclusive create: exactly one first user writes
    // the identity; everyone else reads the winner's id back.
    // A torn read is a winner mid-write — retry briefly before
    // treating an existing invalid file as corrupt evidence to
    // set aside as .bak and claim again.
    for attempt in 0..50 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                use std::io::Write as _;
                let _ = file.write_all(payload.as_bytes());
                return ours;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if let Some(id) = read_valid(&path) {
                    return id;
                }
                if attempt == 25 {
                    let _ = std::fs::rename(&path, data_dir.join("machine.json.bak"));
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    }
    read_valid(&path).unwrap_or(ours)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn machine_id_is_stable_and_hex() {
        let dir = std::env::temp_dir().join(format!("ob-exec-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = machine_id(&dir);
        assert_eq!(first.len(), 32);
        assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(machine_id(&dir), first, "the identity is stable");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn machine_id_regenerates_a_corrupt_file_and_keeps_the_bytes() {
        let dir = std::env::temp_dir().join(format!("ob-exec-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("machine.json"), b"not json").expect("corrupt fixture");
        let id = machine_id(&dir);
        assert_eq!(id.len(), 32);
        assert_eq!(
            std::fs::read(dir.join("machine.json.bak")).expect("backup kept"),
            b"not json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_first_use_agrees_on_one_identity() {
        let dir = std::env::temp_dir().join(format!("ob-machine-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let results: Vec<String> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    let dir = dir.clone();
                    scope.spawn(move || super::machine_id(&dir))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("join"))
                .collect()
        });
        assert!(results.iter().all(|id| id == &results[0]), "{results:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
