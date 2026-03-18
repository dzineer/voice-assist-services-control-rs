use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Instant;

use chrono::Local;

/// Configuration for a managed service.
#[derive(Clone)]
pub struct ServiceConfig {
    pub name: String,
    pub cmd: Vec<String>,
    pub cwd: PathBuf,
    pub port: u16,
    pub host: String,
    pub protocol: String,
    pub depends_on: Vec<String>,
}

/// Runtime state for a service.
pub struct ServiceState {
    pub process: Option<Child>,
    pub running: bool,
    pub starting: bool,
    pub grace_start: Option<Instant>,
}

impl ServiceState {
    pub fn new() -> Self {
        Self {
            process: None,
            running: false,
            starting: false,
            grace_start: None,
        }
    }
}

/// Result of a background start operation, sent back to the UI thread.
pub struct StartResult {
    pub name: String,
    pub child: Option<Child>,
}

/// Result of a background stop operation, sent back to the UI thread.
pub struct StopResult {
    pub name: String,
}

/// A single log entry.
#[derive(Clone)]
pub struct LogLine {
    pub source: String,
    pub text: String,
    pub timestamp: String,
}

impl LogLine {
    pub fn new(source: &str, text: &str) -> Self {
        Self {
            source: source.to_string(),
            text: text.trim_end().to_string(),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
        }
    }
}

/// Resolve the user's login-shell PATH (nvm, Homebrew, etc.).
/// GUI .app bundles inherit a minimal PATH, so we ask the shell.
pub fn shell_path() -> String {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let output = Command::new(&shell)
        .args(["-l", "-c", "echo $PATH"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    match output {
        Ok(o) => {
            let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !p.is_empty() {
                return p;
            }
        }
        Err(_) => {}
    }
    std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin:/usr/sbin:/sbin".into())
}

/// Check if a port is in use (macOS: lsof).
pub fn port_in_use(port: u16) -> bool {
    Command::new("lsof")
        .args(["-ti", &format!(":{}", port)])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Check if a host:port is reachable via TCP connect (fast, 500ms timeout).
pub fn check_reachable(host: &str, port: u16) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::Duration;

    let addr = format!("{}:{}", host, port);
    if let Ok(mut addrs) = addr.to_socket_addrs() {
        if let Some(sock_addr) = addrs.next() {
            return TcpStream::connect_timeout(&sock_addr, Duration::from_millis(500)).is_ok();
        }
    }
    false
}

/// Get PIDs listening on a port.
fn pids_on_port(port: u16) -> Vec<u32> {
    let output = Command::new("lsof")
        .args(["-ti", &format!(":{}", port)])
        .stderr(Stdio::null())
        .output();

    match output {
        Ok(o) => {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter_map(|l| l.trim().parse::<u32>().ok())
                .collect()
        }
        Err(_) => vec![],
    }
}

/// Kill PIDs (SIGTERM then SIGKILL after 500ms).
fn kill_pids(pids: &[u32]) {
    use std::time::Duration;

    for &pid in pids {
        unsafe {
            libc::kill(pid as i32, libc::SIGTERM);
        }
    }
    thread::sleep(Duration::from_millis(500));
    for &pid in pids {
        unsafe {
            libc::kill(pid as i32, libc::SIGKILL);
        }
    }
}

/// Spawn the process (non-blocking part only — no port cleanup).
fn spawn_service(config: &ServiceConfig, log_tx: &Sender<LogLine>) -> Option<Child> {
    log_tx
        .send(LogLine::new(
            &config.name,
            &format!("Starting {}...", config.name),
        ))
        .ok();

    let mut cmd = Command::new(&config.cmd[0]);
    if config.cmd.len() > 1 {
        cmd.args(&config.cmd[1..]);
    }
    cmd.current_dir(&config.cwd)
        .env("PATH", shell_path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Create new process group on unix
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }

    match cmd.spawn() {
        Ok(mut child) => {
            // Stream stdout
            if let Some(stdout) = child.stdout.take() {
                let tx = log_tx.clone();
                let name = config.name.clone();
                thread::spawn(move || {
                    let reader = BufReader::new(stdout);
                    for line in reader.lines() {
                        match line {
                            Ok(l) => {
                                let _ = tx.send(LogLine::new(&name, &l));
                            }
                            Err(_) => break,
                        }
                    }
                });
            }
            // Stream stderr
            if let Some(stderr) = child.stderr.take() {
                let tx = log_tx.clone();
                let name = config.name.clone();
                thread::spawn(move || {
                    let reader = BufReader::new(stderr);
                    for line in reader.lines() {
                        match line {
                            Ok(l) => {
                                let _ = tx.send(LogLine::new(&name, &l));
                            }
                            Err(_) => break,
                        }
                    }
                });
            }
            Some(child)
        }
        Err(e) => {
            log_tx
                .send(LogLine::new(
                    "error",
                    &format!("Failed to start {}: {}", config.name, e),
                ))
                .ok();
            None
        }
    }
}

/// Start a service in a background thread. Port cleanup (lsof, kill, sleep)
/// happens off the UI thread. The spawned Child is sent back via `result_tx`.
pub fn start_service_async(
    config: &ServiceConfig,
    log_tx: &Sender<LogLine>,
    result_tx: &Sender<StartResult>,
) {
    let config = config.clone();
    let log_tx = log_tx.clone();
    let result_tx = result_tx.clone();

    thread::spawn(move || {
        // Kill anything already on the port (blocking — but we're off the UI thread)
        let existing = pids_on_port(config.port);
        if !existing.is_empty() {
            log_tx
                .send(LogLine::new(
                    &config.name,
                    &format!("Killing existing process on port {}...", config.port),
                ))
                .ok();
            kill_pids(&existing);
        }

        let child = spawn_service(&config, &log_tx);
        let _ = result_tx.send(StartResult {
            name: config.name.clone(),
            child,
        });
    });
}

/// Stop a running service. The immediate process kill happens here (fast),
/// but port cleanup runs in a background thread via `stop_service_async`.
pub fn stop_service(name: &str, state: &mut ServiceState, log_tx: &Sender<LogLine>) {
    log_tx
        .send(LogLine::new(name, &format!("Stopping {}...", name)))
        .ok();

    state.starting = false;
    state.grace_start = None;

    if let Some(ref mut child) = state.process {
        #[cfg(unix)]
        {
            let pid = child.id();
            unsafe {
                // Kill the process group
                libc::kill(-(pid as i32), libc::SIGTERM);
            }
        }
        #[cfg(not(unix))]
        {
            let _ = child.kill();
        }
        let _ = child.wait();
    }
    state.process = None;
    state.running = false;
}

/// Run the slow parts of stop (port cleanup) in a background thread.
pub fn stop_service_async(
    name: &str,
    port: u16,
    log_tx: &Sender<LogLine>,
    result_tx: &Sender<StopResult>,
) {
    let name = name.to_string();
    let log_tx = log_tx.clone();
    let result_tx = result_tx.clone();

    thread::spawn(move || {
        // Kill anything lingering on the port (blocking lsof + sleep)
        let pids = pids_on_port(port);
        if !pids.is_empty() {
            kill_pids(&pids);
        }

        log_tx
            .send(LogLine::new(
                &name,
                &format!("{} stopped.", capitalize(&name)),
            ))
            .ok();

        let _ = result_tx.send(StopResult {
            name: name.clone(),
        });
    });
}

/// Check if a process is still alive.
pub fn is_running(state: &mut ServiceState, port: u16) -> bool {
    if let Some(ref mut child) = state.process {
        if child.try_wait().ok().flatten().is_none() {
            return true;
        }
    }
    port_in_use(port)
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().to_string() + c.as_str(),
    }
}
