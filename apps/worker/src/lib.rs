//! Black Shores outbound worker: claims leased runs, executes them through a runtime and
//! launcher, renews the lease, stops the whole task process group when fenced, and
//! reports outputs and the exit code. A successful exit only submits work for review.
pub mod client;
pub mod run;
pub mod runtime;

pub use client::{Client, ClientError};
pub use run::{Config, Outcome, REFUSED_EXIT_CODE, StateLock, Worker, WorkerError, sweep_orphans};
pub use runtime::{
    FakeRuntime, Launcher, Origin, ProviderCli, Refusal, Runtime, Scenario, TrustedFixtureLauncher,
};
