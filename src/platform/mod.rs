//! Platform adapters: the seams where this machine's operating
//! system enters the executor — paths, machine identity,
//! process probes and start-at-sign-in registration. Everything
//! above this layer speaks plain paths and pids.

pub mod autostart;
pub mod machine_id;
pub mod paths;
pub(crate) mod process;
