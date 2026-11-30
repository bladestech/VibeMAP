//! Spawns the built binary in daemon mode and runs the hello / ready / shutdown handshake.

mod common;

use common::TempDir;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[test]
fn daemon_hello_ready_shutdown() {
    let t = TempDir::new("daemon");
    let out = t.path().join("out");
    let port = 38100 + (std::process::id() % 1000) as u16;
    let hello = format!(
        r#"{{"t":"hello","protocol":1,"plugin_version":"test","out_dir":{out:?},"web":{{"bind":"127.0.0.1","port":{port},"mode":"server"}},"palette_path":null,"worlds":[]}}"#,
        out = out.display().to_string(),
    );

    let mut child = Command::new(env!("CARGO_BIN_EXE_vibemap"))
        .arg("daemon")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn vibemap daemon");
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();

    // Read stdout on a helper thread so a silent daemon fails the test instead of hanging it.
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    writeln!(stdin, "{hello}").unwrap();
    stdin.flush().unwrap();

    let ready = loop {
        let line = rx.recv_timeout(Duration::from_secs(15)).expect("no ready message from daemon");
        let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("bad json {line}: {e}"));
        if v["t"] == "ready" {
            break v;
        }
    };
    assert_eq!(ready["protocol"], 1);
    assert_eq!(ready["url"], format!("http://127.0.0.1:{port}/").as_str());

    writeln!(stdin, r#"{{"t":"shutdown"}}"#).unwrap();
    stdin.flush().unwrap();
    drop(stdin);

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            panic!("daemon did not exit within 10 s of shutdown");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(status.code(), Some(0));
}

#[test]
fn daemon_rejects_first_message_that_is_not_hello() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vibemap"))
        .arg("daemon")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn vibemap daemon");
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, r#"{{"t":"shutdown"}}"#).unwrap();
    stdin.flush().unwrap();
    drop(stdin);
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(2));
}
