use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceEntry {
    pub name: String,
    pub cmd: Vec<String>,
    pub cwd: String,
    pub port: u16,
    /// Host for the "Open" browser button (e.g. "0.0.0.0", "localhost"). Defaults to "localhost".
    #[serde(default = "default_host")]
    pub host: String,
    /// Protocol for the "Open" browser button ("http" or "https"). Defaults to "http".
    #[serde(default = "default_protocol")]
    pub protocol: String,
    /// Services this service depends on (by name, from dependencies list).
    #[serde(default)]
    pub depends_on: Vec<String>,
}

/// An external dependency that a managed service relies on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyEntry {
    pub name: String,
    pub port: u16,
    #[serde(default = "default_dep_host")]
    pub host: String,
    /// Whether this dependency is required (true) or optional (false).
    #[serde(default)]
    pub required: bool,
    /// Description shown in the UI.
    #[serde(default)]
    pub description: String,
}

fn default_host() -> String {
    "localhost".into()
}

fn default_dep_host() -> String {
    "127.0.0.1".into()
}

fn default_protocol() -> String {
    "http".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelConfig {
    /// Base directory for resolving relative paths in service cwd fields.
    pub base_dir: String,
    pub services: Vec<ServiceEntry>,
    /// External dependencies that services rely on.
    #[serde(default)]
    pub dependencies: Vec<DependencyEntry>,
}

impl Default for PanelConfig {
    fn default() -> Self {
        Self {
            base_dir: "..".into(),
            services: vec![
                ServiceEntry {
                    name: "backend".into(),
                    cmd: vec![
                        "python3".into(),
                        "-m".into(),
                        "uvicorn".into(),
                        "main:app".into(),
                        "--host".into(),
                        "0.0.0.0".into(),
                        "--port".into(),
                        "8000".into(),
                        "--reload".into(),
                    ],
                    cwd: "backend".into(),
                    port: 8000,
                    host: "0.0.0.0".into(),
                    protocol: "http".into(),
                    depends_on: vec!["lm-studio".into()],
                },
                ServiceEntry {
                    name: "frontend".into(),
                    cmd: vec!["npm".into(), "run".into(), "dev".into()],
                    cwd: "frontend".into(),
                    port: 5173,
                    host: "0.0.0.0".into(),
                    protocol: "https".into(),
                    depends_on: vec!["backend".into()],
                },
            ],
            dependencies: vec![
                DependencyEntry {
                    name: "lm-studio".into(),
                    port: 1234,
                    host: "127.0.0.1".into(),
                    required: true,
                    description: "Local LLM (LM Studio)".into(),
                },
                DependencyEntry {
                    name: "whisper-stt".into(),
                    port: 8787,
                    host: "127.0.0.1".into(),
                    required: false,
                    description: "Whisper STT (phone audio)".into(),
                },
                DependencyEntry {
                    name: "redis".into(),
                    port: 6379,
                    host: "127.0.0.1".into(),
                    required: false,
                    description: "Redis (agent queues)".into(),
                },
            ],
        }
    }
}

impl PanelConfig {
    /// Load from a JSON file, or return the default if the file doesn't exist.
    pub fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(contents) => match serde_json::from_str(&contents) {
                Ok(cfg) => {
                    eprintln!("[config] Loaded {}", path.display());
                    cfg
                }
                Err(e) => {
                    eprintln!("[config] Failed to parse {}: {}", path.display(), e);
                    eprintln!("[config] Using defaults");
                    Self::default()
                }
            },
            Err(_) => {
                eprintln!("[config] No config at {}, creating default", path.display());
                let cfg = Self::default();
                cfg.save(path);
                cfg
            }
        }
    }

    /// Write the config to a JSON file.
    pub fn save(&self, path: &Path) {
        match serde_json::to_string_pretty(self) {
            Ok(json) => {
                if let Err(e) = std::fs::write(path, json) {
                    eprintln!("[config] Failed to write {}: {}", path.display(), e);
                }
            }
            Err(e) => {
                eprintln!("[config] Failed to serialize config: {}", e);
            }
        }
    }

    /// Resolve the base directory to an absolute path.
    pub fn resolve_base_dir(&self, config_dir: &Path) -> PathBuf {
        let base = PathBuf::from(&self.base_dir);
        let abs = if base.is_absolute() {
            base
        } else {
            config_dir.join(base)
        };
        abs.canonicalize().unwrap_or(abs)
    }

    /// Resolve a service's cwd to an absolute path.
    pub fn resolve_service_cwd(&self, service: &ServiceEntry, base_dir: &Path) -> PathBuf {
        let cwd = PathBuf::from(&service.cwd);
        if cwd.is_absolute() {
            cwd
        } else {
            base_dir.join(cwd)
        }
    }
}
