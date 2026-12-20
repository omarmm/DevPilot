//! One module per external tool. Adapters build argv, run it through a
//! [`Runner`](crate::process::Runner) and parse output; they hold no policy.

pub mod apt;
pub mod binaries;
pub mod gh;
pub mod git;
pub mod hardware;
pub mod integrations;
pub mod local_http;
pub mod ssh;
pub mod systemd;
pub mod terminal;
