//! The bridge end to end: a fake daemon speaks the v3 door to the
//! real `openbutler-executor` binary — hello with the shell
//! dialect, auth, subscribe — then sends one `job.run` and reads
//! the streamed output and terminal result back. The executor
//! knows no tool names; the fake daemon speaks only commands.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use openbutler_protocol::envelope::DaemonRequest;
use openbutler_protocol::job::{
    EXECUTOR_PROTOCOL_VERSION, JOB_OUTPUT, JOB_RESULT, JOB_RUN, JobRun, JobSandbox,
};
use serde_json::json;

fn temp_data_dir(tag: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let base = std::env::temp_dir().join(format!(
        "ob-exec-e2e-{tag}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("data dir");
    base
}

fn write_credential(dir: &Path) {
    let body = json!({
        "sessionId": "dev-TEST00001",
        "token": "synthetic-session-token",
        "expiresAt": "2099-01-01T00:00:00.000Z",
    });
    std::fs::write(dir.join("credential.json"), body.to_string()).expect("credential");
}

fn machine_id(dir: &Path) -> String {
    openbutler_executor::paths::machine_id(dir)
}

fn response(id: &str, ok: bool, body: serde_json::Value) -> Vec<u8> {
    let mut map = serde_json::Map::new();
    map.insert(
        "version".to_owned(),
        json!(openbutler_protocol::DAEMON_PROTOCOL_VERSION),
    );
    map.insert("id".to_owned(), json!(id));
    map.insert("ok".to_owned(), json!(ok));
    if ok {
        map.insert("result".to_owned(), body);
    } else {
        map.insert("error".to_owned(), body);
    }
    map.insert("version".to_owned(), json!(EXECUTOR_PROTOCOL_VERSION));
    let mut frame = serde_json::to_vec(&serde_json::Value::Object(map)).expect("response");
    frame.push(b'\n');
    frame
}

fn parse(frame: &[u8]) -> DaemonRequest {
    serde_json::from_slice(frame).expect("frame is a request")
}

/// One newline frame off a byte stream, byte at a time (test frames
/// are small; correctness over speed, same as the daemon harness).
async fn read_frame<R: tokio::io::AsyncRead + Unpin>(reader: &mut R) -> Option<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut frame = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match reader.read(&mut byte).await {
            Ok(0) | Err(_) => return None,
            Ok(_) => {
                if byte[0] == b'\n' {
                    return Some(frame);
                }
                frame.push(byte[0]);
            }
        }
    }
}

#[cfg(windows)]
type ServerDoor = tokio::net::windows::named_pipe::NamedPipeServer;
#[cfg(unix)]
type ServerDoor = tokio::net::UnixListener;
#[cfg(windows)]
type DoorStream = tokio::net::windows::named_pipe::NamedPipeServer;
#[cfg(unix)]
type DoorStream = tokio::net::UnixStream;

fn bind_pipe(endpoint_name: &str) -> ServerDoor {
    #[cfg(windows)]
    {
        tokio::net::windows::named_pipe::ServerOptions::new()
            .first_pipe_instance(true)
            .create(endpoint_name)
            .expect("bind the pipe")
    }
    #[cfg(unix)]
    {
        let _ = std::fs::remove_file(endpoint_name);
        tokio::net::UnixListener::bind(endpoint_name).expect("bind the socket")
    }
}

async fn accept(
    server: ServerDoor,
) -> (
    tokio::io::ReadHalf<DoorStream>,
    tokio::io::WriteHalf<DoorStream>,
) {
    #[cfg(windows)]
    {
        server.connect().await.expect("the executor connects");
        tokio::io::split(server)
    }
    #[cfg(unix)]
    {
        let listener = server;
        let (stream, _) = listener.accept().await.expect("the executor connects");
        tokio::io::split(stream)
    }
}

async fn send<W: tokio::io::AsyncWrite + Unpin>(writer: &mut W, frame: &[u8]) {
    use tokio::io::AsyncWriteExt;
    writer.write_all(frame).await.expect("write the frame");
    writer.flush().await.expect("flush the frame");
}

fn spawn_serve(dir: &Path) -> Child {
    spawn_serve_env(dir, &[])
}

fn spawn_serve_env(dir: &Path, extra_env: &[(&str, &str)]) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_openbutler-executor"));
    command.env("OPENBUTLER_DATA_DIR", dir);
    for (name, value) in extra_env {
        command.env(name, value);
    }
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn the serve")
}

#[tokio::test]
async fn the_real_serve_runs_a_command_end_to_end() {
    let dir = temp_data_dir("run");
    write_credential(&dir);
    let endpoint = openbutler_protocol::endpoint::endpoint_for(&dir);
    let origin = machine_id(&dir);
    let workspace = temp_data_dir("ws");

    let server = bind_pipe(&endpoint.socket_name());
    let mut serve = spawn_serve(&dir);
    let (mut reader, mut writer) = accept(server).await;

    // Hello: the executor declares the v3 range and its shell.
    let hello = parse(&read_frame(&mut reader).await.expect("hello frame"));
    assert_eq!(hello.action, "executor.hello");
    assert_eq!(hello.payload["protocolMin"], EXECUTOR_PROTOCOL_VERSION);
    assert_eq!(hello.payload["protocolMax"], EXECUTOR_PROTOCOL_VERSION);
    let shell = hello.payload["shell"].as_str().expect("shell declared");
    assert!(
        ["powershell", "cmd", "posix"].contains(&shell),
        "dialect key: {shell}"
    );
    let sandbox = hello.payload["sandbox"].as_str().expect("sandbox declared");
    assert!(
        ["mxc", "bwrap", "seatbelt", "none"].contains(&sandbox),
        "boundary wire word: {sandbox}"
    );
    // The command speaks the dialect the executor declared: under
    // MXC that is cmd even on a pwsh machine (packaged pwsh cannot
    // launch in the container).
    let dialect_command = if shell == "powershell" {
        "Write-Output hello-bridge"
    } else {
        "echo hello-bridge"
    };
    send(
        &mut writer,
        &response(
            &hello.id,
            true,
            json!({ "chosenVersion": EXECUTOR_PROTOCOL_VERSION }),
        ),
    )
    .await;

    // Auth.
    let auth = parse(&read_frame(&mut reader).await.expect("auth frame"));
    assert_eq!(auth.action, "auth");
    assert_eq!(auth.version, EXECUTOR_PROTOCOL_VERSION);
    send(
        &mut writer,
        &response(&auth.id, true, json!({ "authenticated": true })),
    )
    .await;

    // Subscribe: this machine's own origin id.
    let subscribe = parse(&read_frame(&mut reader).await.expect("subscribe frame"));
    assert_eq!(subscribe.action, "executor.subscribe");
    assert_eq!(subscribe.payload["originId"], origin);
    send(
        &mut writer,
        &response(&subscribe.id, true, json!({ "subscribed": true })),
    )
    .await;

    // One run job: command in, streamed output + terminal result out.
    let run = JobRun {
        job_id: "job-bridge-1".to_owned(),
        command: dialect_command.to_owned(),
        cwd: None,
        workspace_root: workspace.display().to_string(),
        timeout_seconds: 30,
        sandbox: JobSandbox::Wrap,
    };
    let mut frame = DaemonRequest::new("job-bridge-1", JOB_RUN);
    frame.version = EXECUTOR_PROTOCOL_VERSION;
    frame.payload = serde_json::to_value(&run)
        .expect("run value")
        .as_object()
        .expect("run object")
        .clone();
    let mut bytes = serde_json::to_vec(&frame).expect("run encodes");
    bytes.push(b'\n');
    send(&mut writer, &bytes).await;

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut saw_output = String::new();
    loop {
        let next = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut reader)).await;
        let frame = next.expect("frame before deadline").expect("frame present");
        assert!(Instant::now() < deadline, "result frame in time");
        let request = parse(&frame);
        // Regression pin: every job frame must carry the negotiated
        // executor-door version; the daemon pump drops unstamped
        // frames and the job would hang to timeout.
        assert_eq!(request.version, EXECUTOR_PROTOCOL_VERSION);
        if request.action == JOB_OUTPUT {
            assert_eq!(request.payload["jobId"], "job-bridge-1");
            if let Some(chunk) = request.payload["chunk"].as_str() {
                saw_output.push_str(chunk);
            }
        } else if request.action == JOB_RESULT {
            assert_eq!(request.payload["jobId"], "job-bridge-1");
            assert_eq!(request.payload["state"], "finished");
            assert_eq!(request.payload["exitCode"], 0);
            break;
        }
    }
    assert!(saw_output.contains("hello-bridge"), "output: {saw_output}");

    let _ = serve.kill();
    let _ = serve.wait();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&workspace);
}

/// The hosted relay end to end: definitions written on this
/// machine are reported at subscribe, `host.open` spawns the
/// defined server, `host.input` bytes reach its stdin, and its
/// stdout comes back as `host.data` — the executor never parses
/// either direction.
#[tokio::test]
async fn a_hosted_server_relays_bytes_end_to_end() {
    use base64::Engine as _;
    use openbutler_protocol::job::{
        EXECUTOR_HOSTED_CHANGED, HOST_CLOSE, HOST_CLOSED, HOST_DATA, HOST_INPUT, HOST_OPEN,
        HOST_OPENED, HostClose, HostInput, HostOpen,
    };

    let dir = temp_data_dir("hosted");
    write_credential(&dir);
    let workspace = temp_data_dir("hosted-ws");
    // The fixture script lives inside the workspace: under MXC the
    // only granted reads are the workspace, scratch and the
    // program's own directory, so a script in the repo tree would
    // fail to load on a sandboxed machine.
    let fixture_source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hosted-echo.mjs");
    let fixture = workspace.join("hosted-echo.mjs");
    std::fs::copy(&fixture_source, &fixture).expect("fixture copy");
    let fixture = fixture.display().to_string().replace('\\', "/");
    std::fs::write(
        dir.join("mcp.yaml"),
        format!("echo:\n  transport: stdio\n  command: node\n  args:\n    - \"{fixture}\"\n"),
    )
    .expect("definitions");
    let endpoint = openbutler_protocol::endpoint::endpoint_for(&dir);
    let server = bind_pipe(&endpoint.socket_name());
    let mut serve = spawn_serve(&dir);
    let (mut reader, mut writer) = accept(server).await;

    let hello = parse(&read_frame(&mut reader).await.expect("hello frame"));
    assert_eq!(hello.action, "executor.hello");
    assert!(
        hello.payload["capabilities"]
            .as_array()
            .is_some_and(|caps| caps.iter().any(|cap| cap == "hosted")),
        "the hosted capability is declared: {}",
        hello.payload["capabilities"]
    );
    send(
        &mut writer,
        &response(
            &hello.id,
            true,
            json!({ "chosenVersion": EXECUTOR_PROTOCOL_VERSION }),
        ),
    )
    .await;
    let auth = parse(&read_frame(&mut reader).await.expect("auth frame"));
    send(
        &mut writer,
        &response(&auth.id, true, json!({ "authenticated": true })),
    )
    .await;
    let subscribe = parse(&read_frame(&mut reader).await.expect("subscribe frame"));
    assert_eq!(
        subscribe.payload["hostedServers"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(subscribe.payload["hostedServers"][0]["id"], "echo");
    assert_eq!(subscribe.payload["hostedServers"][0]["transport"], "stdio");
    assert!(
        subscribe.payload["hostedServers"][0]["configHash"]
            .as_str()
            .is_some_and(|hash| !hash.is_empty()),
        "the config hash rides subscribe: {}",
        subscribe.payload["hostedServers"][0]
    );
    send(
        &mut writer,
        &response(&subscribe.id, true, json!({ "subscribed": true })),
    )
    .await;

    // A definition written while the serve runs is reported in
    // place: the pump tick notices the file stamp change and sends
    // the refreshed list without any restart.
    std::fs::write(
        dir.join("mcp.yaml"),
        format!(
            "echo:\n  transport: stdio\n  command: node\n  args:\n    - \"{fixture}\"\nextra:\n  transport: stdio\n  command: node\n  args:\n    - \"{fixture}\"\n"
        ),
    )
    .expect("definitions rewrite");
    let changed = parse(
        &tokio::time::timeout(Duration::from_secs(10), read_frame(&mut reader))
            .await
            .expect("hosted-changed before deadline")
            .expect("frame present"),
    );
    assert_eq!(changed.action, EXECUTOR_HOSTED_CHANGED);
    assert_eq!(
        changed.payload["hostedServers"].as_array().map(Vec::len),
        Some(2),
        "the refreshed list rides the frame: {}",
        changed.payload["hostedServers"]
    );

    let send_frame = |action: &str, payload: serde_json::Value| {
        let mut frame = DaemonRequest::new("s1", action);
        frame.version = EXECUTOR_PROTOCOL_VERSION;
        frame.payload = payload.as_object().expect("payload object").clone();
        let mut bytes = serde_json::to_vec(&frame).expect("frame encodes");
        bytes.push(b'\n');
        bytes
    };

    send(
        &mut writer,
        &send_frame(
            HOST_OPEN,
            serde_json::to_value(HostOpen {
                session_id: "s1".to_owned(),
                server_id: "echo".to_owned(),
                workspace_root: workspace.display().to_string(),
            })
            .expect("open value"),
        ),
    )
    .await;

    let mut opened_ok = false;
    let mut echoed = String::new();
    let closed: bool;
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), read_frame(&mut reader))
            .await
            .expect("frame before deadline")
            .expect("frame present");
        let request = parse(&frame);
        assert_eq!(request.version, EXECUTOR_PROTOCOL_VERSION);
        match request.action.as_str() {
            HOST_OPENED => {
                assert_eq!(request.payload["sessionId"], "s1");
                opened_ok = request.payload["ok"].as_bool() == Some(true);
                assert!(opened_ok, "opened: {:?}", request.payload);
                let input = HostInput {
                    session_id: "s1".to_owned(),
                    data_base64: base64::engine::general_purpose::STANDARD.encode("{\"ping\":1}\n"),
                };
                send(
                    &mut writer,
                    &send_frame(
                        HOST_INPUT,
                        serde_json::to_value(&input).expect("input value"),
                    ),
                )
                .await;
            }
            HOST_DATA => {
                let decoded = base64::engine::general_purpose::STANDARD
                    .decode(request.payload["dataBase64"].as_str().expect("dataBase64"))
                    .expect("bytes");
                echoed.push_str(&String::from_utf8_lossy(&decoded));
                if echoed.contains("ping") {
                    send(
                        &mut writer,
                        &send_frame(
                            HOST_CLOSE,
                            serde_json::to_value(HostClose {
                                session_id: "s1".to_owned(),
                            })
                            .expect("close value"),
                        ),
                    )
                    .await;
                }
            }
            HOST_CLOSED => {
                assert_eq!(request.payload["sessionId"], "s1");
                closed = true;
                break;
            }
            other => panic!("unexpected frame {other}"),
        }
    }

    let _ = serve.kill();
    assert!(opened_ok, "the hosted server opened");
    assert!(echoed.contains("ping"), "relayed reply: {echoed}");
    assert!(closed, "close answered host.closed");
    let _ = serve.wait();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&workspace);
}

#[test]
fn binary_reports_its_own_name_and_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_openbutler-executor"))
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("openbutler-executor "), "{text}");
}

#[test]
fn binary_status_on_clean_dir_exits_2() {
    let dir = temp_data_dir("status");
    let out = Command::new(env!("CARGO_BIN_EXE_openbutler-executor"))
        .arg("--status")
        .env("OPENBUTLER_DATA_DIR", &dir)
        .output()
        .expect("run --status");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stdout).contains("not running"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn binary_shutdown_on_clean_dir_exits_2() {
    let dir = temp_data_dir("shutdown");
    let out = Command::new(env!("CARGO_BIN_EXE_openbutler-executor"))
        .arg("--shutdown")
        .env("OPENBUTLER_DATA_DIR", &dir)
        .output()
        .expect("run --shutdown");
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A typed cancel stops a running job: the sleep job never
/// finishes on its own; the result frame must say cancelled.
#[tokio::test]
async fn a_typed_cancel_stops_a_running_job() {
    use openbutler_protocol::job::JobCancel;
    let dir = temp_data_dir("cancel");
    write_credential(&dir);
    let endpoint = openbutler_protocol::endpoint::endpoint_for(&dir);
    let workspace = temp_data_dir("cancel-ws");
    let server = bind_pipe(&endpoint.socket_name());
    let mut serve = spawn_serve(&dir);
    let (mut reader, mut writer) = accept(server).await;

    let hello = parse(&read_frame(&mut reader).await.expect("hello frame"));
    let shell = hello.payload["shell"]
        .as_str()
        .expect("shell declared")
        .to_owned();
    send(
        &mut writer,
        &response(
            &hello.id,
            true,
            json!({ "chosenVersion": EXECUTOR_PROTOCOL_VERSION }),
        ),
    )
    .await;
    let auth = parse(&read_frame(&mut reader).await.expect("auth frame"));
    send(
        &mut writer,
        &response(&auth.id, true, json!({ "authenticated": true })),
    )
    .await;
    let subscribe = parse(&read_frame(&mut reader).await.expect("subscribe frame"));
    send(
        &mut writer,
        &response(&subscribe.id, true, json!({ "subscribed": true })),
    )
    .await;

    let sleep_command = match shell.as_str() {
        "powershell" => "Start-Sleep -Seconds 30",
        // ping exits instantly under MXC, so duration comes from
        // iteration count, not one long wait.
        "cmd" => "for /L %i in (1,1,5000) do ping -n 1 127.0.0.1 >nul",
        _ => "sleep 30",
    };
    let run = JobRun {
        job_id: "job-cancel-1".to_owned(),
        command: sleep_command.to_owned(),
        cwd: None,
        workspace_root: workspace.display().to_string(),
        timeout_seconds: 60,
        sandbox: JobSandbox::Wrap,
    };
    let mut frame = DaemonRequest::new("job-cancel-1", JOB_RUN);
    frame.version = EXECUTOR_PROTOCOL_VERSION;
    frame.payload = serde_json::to_value(&run)
        .expect("run value")
        .as_object()
        .expect("object")
        .clone();
    let mut bytes = serde_json::to_vec(&frame).expect("run encodes");
    bytes.push(b'\n');
    send(&mut writer, &bytes).await;

    tokio::time::sleep(Duration::from_millis(700)).await;
    let mut cancel = DaemonRequest::new("cancel-1", openbutler_protocol::job::JOB_CANCEL);
    cancel.version = EXECUTOR_PROTOCOL_VERSION;
    cancel.payload = serde_json::to_value(JobCancel {
        job_id: "job-cancel-1".to_owned(),
    })
    .expect("cancel value")
    .as_object()
    .expect("object")
    .clone();
    let mut bytes = serde_json::to_vec(&cancel).expect("cancel encodes");
    bytes.push(b'\n');
    send(&mut writer, &bytes).await;

    let deadline = Instant::now() + Duration::from_secs(15);
    let result_state: String = loop {
        let next = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut reader)).await;
        let frame = next.expect("frame before deadline").expect("frame present");
        assert!(Instant::now() < deadline, "cancelled result in time");
        let request = parse(&frame);
        assert_eq!(request.version, EXECUTOR_PROTOCOL_VERSION);
        if request.action == JOB_RESULT {
            assert_eq!(request.payload["jobId"], "job-cancel-1");
            break request.payload["state"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
        }
    };

    // Kill the serve before asserting on its answer shape, so a
    // failed assertion never orphans the child process.
    let _ = serve.kill();
    assert_eq!(result_state, "cancelled");
    let _ = serve.wait();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&workspace);
}

/// The dialed HTTP endpoint end to end: an http definition is
/// reported at subscribe with its URL, `host.open` dials the
/// address on this machine, the locally resolved header is
/// injected into the first request head (even when it arrives
/// split across input frames), and response bytes relay back.
#[tokio::test]
async fn a_hosted_http_server_dials_and_injects_headers() {
    use base64::Engine as _;
    use openbutler_protocol::job::{
        HOST_CLOSE, HOST_CLOSED, HOST_DATA, HOST_INPUT, HOST_OPEN, HOST_OPENED, HostClose,
        HostInput, HostOpen,
    };

    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("bind probe");
    let port = probe.local_addr().expect("addr").port();
    drop(probe);

    let dir = temp_data_dir("hosted-http");
    write_credential(&dir);
    let workspace = temp_data_dir("hosted-http-ws");
    let headers_out = workspace.join("seen.jsonl");
    let fixture_source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hosted-http.mjs");
    let mut fixture_server = Command::new("node")
        .arg(&fixture_source)
        .env("OB_TEST_PORT", port.to_string())
        .env("OB_TEST_HEADERS_OUT", &headers_out)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("fixture http server");
    // Wait for the fixture to actually listen: the probe port was
    // released before the fixture bound it, and dialing before it
    // is up races the executor's connect.
    let mut fixture_up = false;
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            fixture_up = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(fixture_up, "the http fixture came up");
    std::fs::write(
        dir.join("mcp.yaml"),
        format!(
            "lan:\n  transport: http\n  url: http://127.0.0.1:{port}/mcp\n  headers:\n    Authorization: OB_LAN_TOKEN\n"
        ),
    )
    .expect("definitions");

    let endpoint = openbutler_protocol::endpoint::endpoint_for(&dir);
    let server = bind_pipe(&endpoint.socket_name());
    let mut serve = spawn_serve_env(&dir, &[("OB_LAN_TOKEN", "s3cr3t-value")]);
    let (mut reader, mut writer) = accept(server).await;

    let hello = parse(&read_frame(&mut reader).await.expect("hello frame"));
    send(
        &mut writer,
        &response(
            &hello.id,
            true,
            json!({ "chosenVersion": EXECUTOR_PROTOCOL_VERSION }),
        ),
    )
    .await;
    let auth = parse(&read_frame(&mut reader).await.expect("auth frame"));
    send(
        &mut writer,
        &response(&auth.id, true, json!({ "authenticated": true })),
    )
    .await;
    let subscribe = parse(&read_frame(&mut reader).await.expect("subscribe frame"));
    assert_eq!(subscribe.payload["hostedServers"][0]["id"], "lan");
    assert_eq!(subscribe.payload["hostedServers"][0]["transport"], "http");
    assert_eq!(
        subscribe.payload["hostedServers"][0]["url"],
        format!("http://127.0.0.1:{port}/mcp")
    );
    send(
        &mut writer,
        &response(&subscribe.id, true, json!({ "subscribed": true })),
    )
    .await;

    let send_frame = |action: &str, payload: serde_json::Value| {
        let mut frame = DaemonRequest::new("s1", action);
        frame.version = EXECUTOR_PROTOCOL_VERSION;
        frame.payload = payload.as_object().expect("payload object").clone();
        let mut bytes = serde_json::to_vec(&frame).expect("frame encodes");
        bytes.push(b'\n');
        bytes
    };
    send(
        &mut writer,
        &send_frame(
            HOST_OPEN,
            serde_json::to_value(HostOpen {
                session_id: "s1".to_owned(),
                server_id: "lan".to_owned(),
                workspace_root: workspace.display().to_string(),
            })
            .expect("open value"),
        ),
    )
    .await;

    let request_head = "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n\r\n{}";
    let (first, second) = request_head.split_at(request_head.len() / 2);
    let mut opened_ok = false;
    let mut echoed = String::new();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), read_frame(&mut reader))
            .await
            .expect("frame before deadline")
            .expect("frame present");
        let request = parse(&frame);
        match request.action.as_str() {
            HOST_OPENED => {
                opened_ok = request.payload["ok"].as_bool() == Some(true);
                assert!(opened_ok, "opened: {:?}", request.payload);
                assert_eq!(request.payload["boundary"], "direct");
                for part in [first, second] {
                    let input = HostInput {
                        session_id: "s1".to_owned(),
                        data_base64: base64::engine::general_purpose::STANDARD.encode(part),
                    };
                    send(
                        &mut writer,
                        &send_frame(
                            HOST_INPUT,
                            serde_json::to_value(&input).expect("input value"),
                        ),
                    )
                    .await;
                }
            }
            HOST_DATA => {
                let decoded = base64::engine::general_purpose::STANDARD
                    .decode(request.payload["dataBase64"].as_str().expect("dataBase64"))
                    .expect("bytes");
                echoed.push_str(&String::from_utf8_lossy(&decoded));
                if echoed.contains("s3cr3t-value") {
                    send(
                        &mut writer,
                        &send_frame(
                            HOST_CLOSE,
                            serde_json::to_value(HostClose {
                                session_id: "s1".to_owned(),
                            })
                            .expect("close value"),
                        ),
                    )
                    .await;
                }
            }
            HOST_CLOSED => break,
            other => panic!("unexpected frame {other}"),
        }
    }
    assert!(opened_ok);
    assert!(
        echoed.contains("s3cr3t-value"),
        "the response rode the relay back: {echoed}"
    );
    let seen = std::fs::read_to_string(&headers_out).expect("server saw the request");
    assert!(
        seen.contains("s3cr3t-value"),
        "the injected header reached the server: {seen}"
    );
    let _ = serve.kill();
    let _ = serve.wait();
    let _ = fixture_server.kill();
    let _ = fixture_server.wait();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&workspace);
}

/// The dialed HTTPS endpoint end to end: the executor terminates
/// TLS toward the server (web roots plus the private CA named by
/// `OB_EXECUTOR_TLS_ROOTS`), injects the locally resolved header
/// into the plaintext head, and relays the response back.
#[tokio::test]
#[allow(deprecated)]
async fn a_hosted_https_server_dials_tls_and_injects_headers() {
    use base64::Engine as _;
    use openbutler_protocol::job::{
        HOST_CLOSE, HOST_CLOSED, HOST_DATA, HOST_INPUT, HOST_OPEN, HOST_OPENED, HostClose,
        HostInput, HostOpen,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let _ = rustls::crypto::ring::default_provider().install_default();
    let certified = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()])
        .expect("self-signed fixture cert");
    let certs: Vec<rustls::pki_types::CertificateDer<'_>> =
        rustls_pemfile::certs(&mut certified.cert.pem().as_bytes())
            .collect::<Result<Vec<_>, _>>()
            .expect("cert parses");
    let key = rustls_pemfile::private_key(&mut certified.signing_key.serialize_pem().as_bytes())
        .expect("key parses")
        .expect("key present");
    let server_config = std::sync::Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .expect("server config"),
    );
    let acceptor = tokio_rustls::TlsAcceptor::from(server_config);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind tls fixture");
    let port = listener.local_addr().expect("addr").port();
    let seen_auth: std::sync::Arc<std::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(None));
    let seen_server = seen_auth.clone();
    let server_task = tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let Ok(mut tls) = acceptor.accept(stream).await else {
            return;
        };
        let mut raw: Vec<u8> = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            match tls.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    raw.extend_from_slice(&buffer[..count]);
                    let text = String::from_utf8_lossy(&raw);
                    if text.contains("\r\n\r\n") {
                        let auth = text
                            .lines()
                            .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
                            .map(|line| {
                                line.split_once(':')
                                    .map_or("", |(_, value)| value)
                                    .trim()
                                    .to_owned()
                            });
                        *seen_server
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner) = auth;
                        let body = format!(
                            "{{\"auth\":{:?}}}",
                            seen_server
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .clone()
                                .unwrap_or_default()
                        );
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = tls.write_all(response.as_bytes()).await;
                        let _ = tls.flush().await;
                        break;
                    }
                }
            }
        }
    });

    let dir = temp_data_dir("hosted-https");
    write_credential(&dir);
    let workspace = temp_data_dir("hosted-https-ws");
    let ca_path = workspace.join("ca.pem");
    std::fs::write(&ca_path, certified.cert.pem()).expect("ca file");
    std::fs::write(
        dir.join("mcp.yaml"),
        format!(
            "lan:\n  transport: http\n  url: https://127.0.0.1:{port}/mcp\n  headers:\n    Authorization: OB_LAN_TOKEN\n"
        ),
    )
    .expect("definitions");

    let endpoint = openbutler_protocol::endpoint::endpoint_for(&dir);
    let server = bind_pipe(&endpoint.socket_name());
    let mut serve = spawn_serve_env(
        &dir,
        &[
            ("OB_LAN_TOKEN", "s3cr3t-value"),
            ("OB_EXECUTOR_TLS_ROOTS", ca_path.to_str().expect("ca path")),
        ],
    );
    let (mut reader, mut writer) = accept(server).await;

    let hello = parse(&read_frame(&mut reader).await.expect("hello frame"));
    send(
        &mut writer,
        &response(
            &hello.id,
            true,
            json!({ "chosenVersion": EXECUTOR_PROTOCOL_VERSION }),
        ),
    )
    .await;
    let auth = parse(&read_frame(&mut reader).await.expect("auth frame"));
    send(
        &mut writer,
        &response(&auth.id, true, json!({ "authenticated": true })),
    )
    .await;
    let subscribe = parse(&read_frame(&mut reader).await.expect("subscribe frame"));
    assert_eq!(subscribe.payload["hostedServers"][0]["transport"], "http");
    assert_eq!(
        subscribe.payload["hostedServers"][0]["url"],
        format!("https://127.0.0.1:{port}/mcp")
    );
    send(
        &mut writer,
        &response(&subscribe.id, true, json!({ "subscribed": true })),
    )
    .await;

    let send_frame = |action: &str, payload: serde_json::Value| {
        let mut frame = DaemonRequest::new("s1", action);
        frame.version = EXECUTOR_PROTOCOL_VERSION;
        frame.payload = payload.as_object().expect("payload object").clone();
        let mut bytes = serde_json::to_vec(&frame).expect("frame encodes");
        bytes.push(b'\n');
        bytes
    };
    send(
        &mut writer,
        &send_frame(
            HOST_OPEN,
            serde_json::to_value(HostOpen {
                session_id: "s1".to_owned(),
                server_id: "lan".to_owned(),
                workspace_root: workspace.display().to_string(),
            })
            .expect("open value"),
        ),
    )
    .await;

    let request_head = "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n\r\n{}";
    let (first, second) = request_head.split_at(request_head.len() / 2);
    let mut echoed = String::new();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(15), read_frame(&mut reader))
            .await
            .expect("frame before deadline")
            .expect("frame present");
        let request = parse(&frame);
        match request.action.as_str() {
            HOST_OPENED => {
                assert_eq!(request.payload["boundary"], "direct");
                assert_eq!(request.payload["ok"], true, "{:?}", request.payload);
                for part in [first, second] {
                    let input = HostInput {
                        session_id: "s1".to_owned(),
                        data_base64: base64::engine::general_purpose::STANDARD.encode(part),
                    };
                    send(
                        &mut writer,
                        &send_frame(
                            HOST_INPUT,
                            serde_json::to_value(&input).expect("input value"),
                        ),
                    )
                    .await;
                }
            }
            HOST_DATA => {
                let decoded = base64::engine::general_purpose::STANDARD
                    .decode(request.payload["dataBase64"].as_str().expect("dataBase64"))
                    .expect("bytes");
                echoed.push_str(&String::from_utf8_lossy(&decoded));
                if echoed.contains("s3cr3t-value") {
                    send(
                        &mut writer,
                        &send_frame(
                            HOST_CLOSE,
                            serde_json::to_value(HostClose {
                                session_id: "s1".to_owned(),
                            })
                            .expect("close value"),
                        ),
                    )
                    .await;
                }
            }
            HOST_CLOSED => break,
            other => panic!("unexpected frame {other}"),
        }
    }
    assert!(
        echoed.contains("s3cr3t-value"),
        "the tls response rode the relay back: {echoed}"
    );
    assert_eq!(
        seen_auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_deref(),
        Some("s3cr3t-value"),
        "the injected header reached the tls server"
    );
    let _ = server_task.await;
    let _ = serve.kill();
    let _ = serve.wait();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&workspace);
}

/// Sends one `job.run` and collects the concatenated output plus
/// the terminal result fields. Sequential jobs on one connection.
async fn run_one_job<R, W>(
    reader: &mut R,
    writer: &mut W,
    job: &JobRun,
) -> (String, String, Option<i64>, String, String)
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut frame = DaemonRequest::new(&job.job_id, JOB_RUN);
    frame.version = EXECUTOR_PROTOCOL_VERSION;
    frame.payload = serde_json::to_value(job)
        .expect("run value")
        .as_object()
        .expect("run object")
        .clone();
    let mut bytes = serde_json::to_vec(&frame).expect("run encodes");
    bytes.push(b'\n');
    send(writer, &bytes).await;

    let mut output = String::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let next = tokio::time::timeout(Duration::from_secs(5), read_frame(reader)).await;
        let frame = next.expect("frame before deadline").expect("frame present");
        assert!(Instant::now() < deadline, "result frame in time");
        let request = parse(&frame);
        assert_eq!(request.version, EXECUTOR_PROTOCOL_VERSION);
        if request.action == JOB_OUTPUT {
            assert_eq!(request.payload["jobId"], job.job_id);
            if let Some(chunk) = request.payload.get("chunk").and_then(|v| v.as_str()) {
                output.push_str(chunk);
            }
        } else if request.action == JOB_RESULT {
            assert_eq!(request.payload["jobId"], job.job_id);
            let state = request
                .payload
                .get("state")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            let exit_code = request.payload.get("exitCode").and_then(|v| v.as_i64());
            let boundary = request
                .payload
                .get("boundary")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            let error = request
                .payload
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            return (output, state, exit_code, boundary, error);
        }
    }
}

/// Per-job sandbox modes end to end against the real binary:
/// plain writes outside the workspace and honestly reports
/// `none`, wrap keeps the hello-declared confinement, and
/// read-only denies the inside write while reads succeed — or
/// refuses with the pinned sentence where the declared backend
/// cannot do read-only. The hello capability pair itself never
/// changes: it stays the process default every job overrides.
#[tokio::test]
async fn per_job_sandbox_modes_hold_end_to_end() {
    const REFUSAL: &str = "Read-only sandbox is not supported by this machine's sandbox backend; the job was refused rather than run with a weaker boundary.";
    let dir = temp_data_dir("modes");
    write_credential(&dir);
    let endpoint = openbutler_protocol::endpoint::endpoint_for(&dir);
    let workspace = temp_data_dir("modes-ws");
    let outside = temp_data_dir("modes-out");
    let seed = workspace.join("seed.txt");
    std::fs::write(&seed, "seed-ok").expect("seed");

    let server = bind_pipe(&endpoint.socket_name());
    let mut serve = spawn_serve(&dir);
    let (mut reader, mut writer) = accept(server).await;

    let hello = parse(&read_frame(&mut reader).await.expect("hello frame"));
    let shell = hello.payload["shell"]
        .as_str()
        .expect("shell declared")
        .to_owned();
    let hello_sandbox = hello.payload["sandbox"]
        .as_str()
        .expect("sandbox declared")
        .to_owned();
    send(
        &mut writer,
        &response(
            &hello.id,
            true,
            json!({ "chosenVersion": EXECUTOR_PROTOCOL_VERSION }),
        ),
    )
    .await;
    let auth = parse(&read_frame(&mut reader).await.expect("auth frame"));
    send(
        &mut writer,
        &response(&auth.id, true, json!({ "authenticated": true })),
    )
    .await;
    let subscribe = parse(&read_frame(&mut reader).await.expect("subscribe frame"));
    send(
        &mut writer,
        &response(&subscribe.id, true, json!({ "subscribed": true })),
    )
    .await;

    let write_cmd = |target: &Path| -> String {
        match shell.as_str() {
            "powershell" => format!("Set-Content -LiteralPath '{}' -Value ok", target.display()),
            "cmd" => format!("echo ok> \"{}\"", target.display()),
            _ => format!("printf ok > '{}'", target.display()),
        }
    };
    let read_cmd = |target: &Path| -> String {
        match shell.as_str() {
            "powershell" => format!("Get-Content -LiteralPath '{}' -Raw", target.display()),
            "cmd" => format!("type \"{}\"", target.display()),
            _ => format!("cat '{}'", target.display()),
        }
    };
    let job = |job_id: &str, command: String, sandbox: JobSandbox| JobRun {
        job_id: job_id.to_owned(),
        command,
        cwd: None,
        workspace_root: workspace.display().to_string(),
        timeout_seconds: 30,
        sandbox,
    };

    let plain_target = outside.join("plain.txt");
    let plain = run_one_job(
        &mut reader,
        &mut writer,
        &job(
            "job-mode-plain",
            write_cmd(&plain_target),
            JobSandbox::Plain,
        ),
    )
    .await;
    let wrap_target = outside.join("wrap.txt");
    let wrap = run_one_job(
        &mut reader,
        &mut writer,
        &job("job-mode-wrap", write_cmd(&wrap_target), JobSandbox::Wrap),
    )
    .await;
    let ro_read = run_one_job(
        &mut reader,
        &mut writer,
        &job("job-mode-ro-read", read_cmd(&seed), JobSandbox::ReadOnly),
    )
    .await;
    let ro_denied = workspace.join("denied.txt");
    let ro_write = run_one_job(
        &mut reader,
        &mut writer,
        &job(
            "job-mode-ro-write",
            write_cmd(&ro_denied),
            JobSandbox::ReadOnly,
        ),
    )
    .await;

    let _ = serve.kill();
    let _ = serve.wait();

    let supported = ["mxc", "bwrap", "seatbelt"].contains(&hello_sandbox.as_str());
    let compound = format!("{hello_sandbox}-read-only");

    let (_out, state, exit_code, boundary, error) = &plain;
    assert_eq!(boundary, "none", "plain reports no boundary: {error}");
    assert_eq!(state, "finished", "plain run finishes: {error}");
    assert_eq!(*exit_code, Some(0), "plain outside write exits clean");
    assert!(
        plain_target.is_file(),
        "plain spawn wrote outside the workspace"
    );

    let (_out, _state, exit_code, boundary, error) = &wrap;
    assert_eq!(
        boundary, &hello_sandbox,
        "wrap reports the hello-declared boundary: {error}"
    );
    if supported {
        assert!(!wrap_target.exists(), "wrap refused the outside write");
        assert_ne!(*exit_code, Some(0), "outside write must not succeed");
    } else {
        assert!(
            wrap_target.is_file(),
            "no backend exists to confine with; the honest none spawn wrote"
        );
    }

    let (output, state, exit_code, boundary, error) = &ro_read;
    let (_wout, wstate, wexit, wboundary, werror) = &ro_write;
    if supported {
        assert_eq!(state, "finished", "the read-only read runs: {error}");
        assert_eq!(*exit_code, Some(0), "the read exits clean");
        assert!(output.contains("seed-ok"), "output: {output}");
        assert_eq!(boundary, &compound, "the read-only fact rides the result");
        assert!(!ro_denied.exists(), "read-only refused the inside write");
        assert_ne!(*wexit, Some(0), "inside write must not succeed");
        assert_eq!(wboundary, &compound);
        let _ = wstate;
        let _ = werror;
    } else {
        assert_eq!(state, "failed");
        assert_eq!(error, REFUSAL, "the pinned refusal sentence");
        assert_eq!(boundary, "none", "nothing ran, so no boundary is claimed");
        assert_eq!(wstate, "failed");
        assert_eq!(werror, REFUSAL);
        assert!(!ro_denied.exists(), "a refused job writes nothing");
    }

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&workspace);
    let _ = std::fs::remove_dir_all(&outside);
}
