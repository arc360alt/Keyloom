//! The connection to the Python bridge (`bridge/gk6x_bridge.py`), which drives the keyboards through OpenGK6X.
//!
//! One long-lived child process; requests and replies are JSON lines matched by id. Calls block, so they are
//! made from background tasks. Events the bridge sends on its own (write progress, live mode ending) are queued
//! for the UI to pick up.

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::setup::Paths;

type Pending = Arc<Mutex<HashMap<u64, Sender<Result<Value, String>>>>>;

pub struct Bridge {
    child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    pending: Pending,
    next_id: AtomicU64,
    pub events: Arc<Mutex<Vec<Value>>>,
    pub stderr_tail: Arc<Mutex<Vec<String>>>,
    alive: Arc<std::sync::atomic::AtomicBool>,
}

impl Bridge {
    pub fn start(paths: &Paths, python: &str) -> Result<Self> {
        paths.write_bridge()?;
        let mut cmd = Command::new(python);
        cmd.arg("-I")
            .arg("-u")
            .arg(paths.bridge_script())
            .env("GK6X_OPENGK6X_DIR", paths.opengk6x())
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("KEYLOOM_HOME", &paths.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if paths.vendor().join("device/modellist.json").is_file() {
            cmd.env("GK6X_VENDOR_DIR", paths.vendor());
        }
        let mut child = cmd.spawn().map_err(|e| anyhow!("can't start {python}: {e}"))?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let pending: Pending = Arc::default();
        let events: Arc<Mutex<Vec<Value>>> = Arc::default();
        let stderr_tail: Arc<Mutex<Vec<String>>> = Arc::default();
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();

        {
            let pending = pending.clone();
            let events = events.clone();
            let alive = alive.clone();
            std::thread::spawn(move || {
                let mut ready_tx = Some(ready_tx);
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                        eprintln!("bridge: {line}");
                        continue;
                    };
                    if let Some(ev) = msg.get("event").and_then(|e| e.as_str()) {
                        if ev == "ready" {
                            if let Some(tx) = ready_tx.take() {
                                let _ = tx.send(Ok(()));
                            }
                        } else {
                            events.lock().unwrap().push(msg);
                        }
                        continue;
                    }
                    let Some(id) = msg.get("id").and_then(|i| i.as_u64()) else { continue };
                    if let Some(tx) = pending.lock().unwrap().remove(&id) {
                        let reply = if msg["ok"].as_bool() == Some(true) {
                            Ok(msg["result"].clone())
                        } else {
                            Err(msg["error"].as_str().unwrap_or("unknown error").to_string())
                        };
                        let _ = tx.send(reply);
                    }
                }
                alive.store(false, Ordering::SeqCst);
                if let Some(tx) = ready_tx.take() {
                    let _ = tx.send(Err("the backend exited while starting".into()));
                }
                for (_, tx) in pending.lock().unwrap().drain() {
                    let _ = tx.send(Err("the backend stopped".into()));
                }
            });
        }
        {
            let tail = stderr_tail.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    eprintln!("bridge: {line}");
                    let mut t = tail.lock().unwrap();
                    t.push(line);
                    let excess = t.len().saturating_sub(40);
                    t.drain(..excess);
                }
            });
        }

        let bridge = Self {
            child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            pending,
            next_id: AtomicU64::new(1),
            events,
            stderr_tail,
            alive,
        };
        match ready_rx.recv_timeout(Duration::from_secs(20)) {
            Ok(Ok(())) => Ok(bridge),
            Ok(Err(e)) => bail!("{e}: {}", bridge.last_errors()),
            Err(_) => bail!("the backend didn't start in time: {}", bridge.last_errors()),
        }
    }

    pub fn last_errors(&self) -> String {
        std::thread::sleep(Duration::from_millis(100));
        let t = self.stderr_tail.lock().unwrap();
        t.iter().rev().take(6).rev().cloned().collect::<Vec<_>>().join("\n")
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Send one request and wait for its reply.
    pub fn call(&self, cmd: &str, args: Value) -> Result<Value> {
        self.call_timeout(cmd, args, Duration::from_secs(180))
    }

    pub fn call_timeout(&self, cmd: &str, args: Value, timeout: Duration) -> Result<Value> {
        if !self.is_alive() {
            bail!("the backend isn't running");
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(id, tx);
        let line = json!({"id": id, "cmd": cmd, "args": args}).to_string();
        {
            let mut stdin = self.stdin.lock().unwrap();
            if let Err(e) = writeln!(stdin, "{line}").and_then(|_| stdin.flush()) {
                self.pending.lock().unwrap().remove(&id);
                bail!("can't reach the backend: {e}");
            }
        }
        match rx.recv_timeout(timeout) {
            Ok(Ok(v)) => Ok(v),
            Ok(Err(e)) => Err(anyhow!(e)),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                bail!("the backend didn't answer `{cmd}` in time")
            }
        }
    }

    pub fn take_events(&self) -> Vec<Value> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    /// Close stdin (the bridge then stops live mode, restoring the keyboard's profile) and wait briefly.
    pub fn shutdown(&self) {
        // Replacing stdin with a closed pipe isn't possible; ask nicely by sending EOF via kill of the pipe:
        // the simplest portable way is to drop our end, which we can't do through &self, so send `live_stop`
        // first and then terminate.
        let _ = self.call_timeout("live_stop", json!({}), Duration::from_secs(6));
        let mut child = self.child.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        if self.is_alive() {
            self.shutdown();
        }
    }
}
