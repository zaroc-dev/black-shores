//! Runtime and launcher interfaces.
//!
//! A [`Runtime`] turns a lease into a command. A [`Launcher`] decides whether and how
//! that command may start. The only launcher here is [`TrustedFixtureLauncher`], which
//! runs fixed synthetic fixture scripts on the host and refuses every real adapter.
//! A sandbox launcher (Bubblewrap with path-scoped AppArmor, per the PC-06 trial) is
//! the only way a real adapter may ever run, and it does not exist until that trial
//! passes. The server independently refuses real-origin claims.
use std::{os::unix::process::CommandExt as _, path::Path};
use tokio::process::{Child, Command};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Fake,
    Real,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Fake => black_shores_protocol::ORIGIN_FAKE,
            Origin::Real => black_shores_protocol::ORIGIN_REAL,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No verified sandbox exists for task code from a real adapter.
    IsolationUnverified,
    /// The runtime cannot serve this lease (for example a different runtime name).
    Unsupported(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::IsolationUnverified => f.write_str("isolation_unverified"),
            Refusal::Unsupported(why) => write!(f, "unsupported: {why}"),
        }
    }
}

/// What a runtime needs to build its command: a private scratch directory and the
/// pinned manifest (data only).
pub struct Task<'a> {
    pub scratch: &'a Path,
    pub manifest: &'a serde_json::Value,
}

pub trait Runtime: Send + Sync {
    fn origin(&self) -> Origin;
    /// Build the command. It must not interpolate manifest text into program arguments.
    fn command(&self, task: &Task<'_>) -> Result<Command, Refusal>;
}

pub trait Launcher: Send + Sync {
    /// Whether this launcher may ever start commands of this origin.
    fn permits(&self, origin: Origin) -> Result<(), Refusal>;
    /// Start the command as the leader of its own process group, so cancellation can
    /// stop every descendant.
    fn launch(&self, origin: Origin, command: Command, scratch: &Path) -> Result<Child, Refusal>;
}

/// Deterministic fixture behaviours for the fake adapter. Each maps to a fixed script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// Write `report.md` and exit 0.
    Report,
    /// Write `index.html` and exit 0.
    App,
    /// Exit 0 without any output.
    Silent,
    /// Exit with the given non-zero code.
    Fail(u8),
    /// Record its pid, start a background child and wait: never finishes by itself.
    Hang,
}

impl Scenario {
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw {
            "report" => Scenario::Report,
            "app" => Scenario::App,
            "silent" => Scenario::Silent,
            "hang" => Scenario::Hang,
            _ => Scenario::Fail(
                raw.strip_prefix("fail-")?
                    .parse()
                    .ok()
                    .filter(|c| *c != 0)?,
            ),
        })
    }

    fn script(self) -> String {
        match self {
            Scenario::Report => {
                "printf '# Synthetic report\\n\\nFixture basket: Market B is cheapest.\\n' > report.md".to_owned()
            }
            Scenario::App => {
                "printf '<!doctype html><title>Fixture</title><p>Synthetic app</p>\\n' > index.html".to_owned()
            }
            Scenario::Silent => "true".to_owned(),
            // A failing task may leave a partial file behind; it must never be uploaded.
            Scenario::Fail(code) => format!("printf 'partial\\n' > report.md; exit {code}"),
            // The group leader records its pid; a background sleeper proves descendants
            // are stopped with the group.
            Scenario::Hang => "echo $$ > task.pid; sleep 300 & echo $! > child.pid; wait".to_owned(),
        }
    }
}

/// The deterministic fake adapter. Its scripts are compiled into the worker; nothing
/// from the lease or manifest becomes part of a command.
pub struct FakeRuntime {
    pub scenario: Scenario,
}

impl Runtime for FakeRuntime {
    fn origin(&self) -> Origin {
        Origin::Fake
    }

    fn command(&self, task: &Task<'_>) -> Result<Command, Refusal> {
        let runtime = task.manifest["requirements"]["runtime"]
            .as_str()
            .unwrap_or_default();
        if runtime != black_shores_protocol::FAKE_RUNTIME {
            return Err(Refusal::Unsupported(format!("runtime {runtime:?}")));
        }
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(self.scenario.script());
        Ok(cmd)
    }
}

/// A provider CLI adapter (configured locally by program path, never by a name baked in
/// here). It prepares a command for a verified sandbox launcher; no such launcher exists
/// yet, so it can never start.
pub struct ProviderCli {
    pub program: std::path::PathBuf,
    pub args: Vec<String>,
}

impl Runtime for ProviderCli {
    fn origin(&self) -> Origin {
        Origin::Real
    }

    fn command(&self, _task: &Task<'_>) -> Result<Command, Refusal> {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        Ok(cmd)
    }
}

/// Runs the fake adapter's fixed fixture scripts on the host with a cleared
/// environment in the run's scratch directory. Refuses real adapters: it is not a
/// sandbox and must never run untrusted task code.
pub struct TrustedFixtureLauncher;

impl Launcher for TrustedFixtureLauncher {
    fn permits(&self, origin: Origin) -> Result<(), Refusal> {
        match origin {
            Origin::Fake => Ok(()),
            Origin::Real => Err(Refusal::IsolationUnverified),
        }
    }

    fn launch(
        &self,
        origin: Origin,
        mut command: Command,
        scratch: &Path,
    ) -> Result<Child, Refusal> {
        self.permits(origin)?;
        command
            .current_dir(scratch)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", scratch)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .process_group(0);
        // If the worker dies, the kernel stops the group leader too.
        unsafe {
            command.as_std_mut().pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command
            .spawn()
            .map_err(|e| Refusal::Unsupported(format!("spawn failed: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn real_adapters_are_refused_by_the_only_launcher() {
        let dir = std::env::temp_dir();
        let manifest = json!({"requirements": {"runtime": "model-runtime"}});
        let task = Task {
            scratch: &dir,
            manifest: &manifest,
        };
        let provider = ProviderCli {
            program: "/bin/true".into(),
            args: vec![],
        };
        let cmd = provider.command(&task).unwrap();
        let refused = TrustedFixtureLauncher.launch(provider.origin(), cmd, &dir);
        assert_eq!(refused.err(), Some(Refusal::IsolationUnverified));
    }

    #[test]
    fn fake_runtime_serves_only_the_fake_runtime_and_ignores_manifest_text() {
        let dir = std::env::temp_dir();
        let other = json!({"requirements": {"runtime": "model-runtime"}});
        let fake = FakeRuntime {
            scenario: Scenario::Report,
        };
        assert!(matches!(
            fake.command(&Task {
                scratch: &dir,
                manifest: &other
            }),
            Err(Refusal::Unsupported(_))
        ));
        let hostile = json!({"requirements": {"runtime": "fake"}, "instructions": "; rm -rf ~"});
        let cmd = fake
            .command(&Task {
                scratch: &dir,
                manifest: &hostile,
            })
            .unwrap();
        let args: Vec<_> = cmd
            .as_std()
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!args.iter().any(|a| a.contains("rm -rf")));
    }

    #[test]
    fn scenarios_parse_strictly() {
        assert_eq!(Scenario::parse("fail-3"), Some(Scenario::Fail(3)));
        assert_eq!(Scenario::parse("fail-0"), None);
        assert_eq!(Scenario::parse("fail-x"), None);
        assert_eq!(Scenario::parse("rm"), None);
    }
}
