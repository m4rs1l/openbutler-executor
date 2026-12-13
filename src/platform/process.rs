//! Process probes over the local process table: whether a pid
//! lives, and whether it really is this binary — a pid file is
//! data, not proof, so a leftover or an OS-reused pid must
//! never read as a running serve.

pub(crate) fn pid_alive(pid: u64) -> bool {
    let Ok(mut system) = sysinfo::System::new() else {
        return false;
    };
    let target = sysinfo::Pid::from_u32(pid as u32);
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[target]), true);
    system.process(target).is_some()
}

/// Whether `pid` is alive AND really this binary — the pid file is
/// data, not proof: a crashed run's leftover and a pid the OS reused
/// for another process both read as false. Identity by executable
/// path stem OR process name, either sufficing: Linux truncates
/// comm to 15 chars (`openbutler-exec`) and test harnesses run
/// hashed copies whose stems carry a hash suffix.
pub(crate) fn is_executor_process(pid: u64) -> bool {
    let Ok(mut system) = sysinfo::System::new() else {
        return false;
    };
    let target = sysinfo::Pid::from_u32(pid as u32);
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[target]), true);
    let Some(process) = system.process(target) else {
        return false;
    };
    let stem = process
        .exe()
        .and_then(|path| path.file_stem())
        .map(|stem| stem.to_string_lossy().to_lowercase());
    let name = process.name().to_string_lossy().to_lowercase();
    let stem_ok = stem
        .as_deref()
        .map(|stem| stem == "openbutler-executor" || stem.starts_with("openbutler-executor-"))
        .unwrap_or(false);
    stem_ok
        || name == "openbutler-executor"
        || name == "openbutler-executor.exe"
        || name == "openbutler-exec"
}

/// Signals the process at `pid` (the shutdown path): the caller
/// has already verified the pid really is this binary. Answers
/// whether the signal was delivered.
pub(crate) fn terminate(pid: u64) -> bool {
    let Ok(mut system) = sysinfo::System::new() else {
        return false;
    };
    let target = sysinfo::Pid::from_u32(pid as u32);
    system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[target]), true);
    let Some(process) = system.process(target) else {
        return false;
    };
    process.kill()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn alive_pid_is_alive_and_dead_pid_is_not() {
        let me = u64::from(std::process::id());
        assert!(pid_alive(me), "this process lives");
        assert!(!pid_alive(999_999_999), "no such process");
    }

    #[test]
    fn this_test_process_is_not_the_executor() {
        let me = u64::from(std::process::id());
        assert!(
            !is_executor_process(me),
            "the test harness is never mistaken for the serve"
        );
    }
}
