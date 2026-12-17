use std::thread;
use std::time::Duration;

use android::{ActivityManager, PackageManager, ProcessTable};

use crate::{Config, Log};

/// Restarts the processes of applications, so that they load the fonts again.
///
/// Processes are killed as the low-memory killer does; the system restarts persistent and
/// visible ones by itself.
pub struct ProcessRestart;

impl ProcessRestart {
    /// How long to give the system to bring persistent processes back before returning.
    pub const SETTLE_TIME: Duration = Duration::from_millis(500);

    /// Restarts the processes of `targets`: package names, `@home` (the default home
    /// application) and `@background` (every process the activity manager may kill safely).
    /// Returns the targets restarted, with `@home` resolved to its package; failures are logged.
    pub fn run(targets: &[String], log: &mut Log) -> Vec<String> {
        let mut restarted = Vec::new();
        for target in targets {
            if target == Config::BACKGROUND {
                match ActivityManager::kill_background() {
                    Ok(()) => {
                        log.info("restarted the background applications");
                        restarted.push(target.clone());
                    }
                    Err(error) => log.warning(format!("cannot restart the background applications: {error}")),
                }
                continue;
            }
            let package = if target == Config::HOME {
                let user = ActivityManager::current_user().unwrap_or(0);
                match PackageManager::home_package(user) {
                    Ok(Some(package)) => package,
                    Ok(None) | Err(_) => {
                        log.warning("cannot resolve the home application");
                        continue;
                    }
                }
            } else {
                target.clone()
            };
            if ProcessRestart::package(&package, log) {
                log.info(format!("restarted {package}"));
                restarted.push(package);
            }
        }
        if !restarted.is_empty() {
            thread::sleep(ProcessRestart::SETTLE_TIME);
        }
        restarted
    }

    /// Kills the processes of `package`. Returns whether it had any.
    pub fn package(package: &str, log: &mut Log) -> bool {
        let processes = ProcessTable::of_package(package).unwrap_or_default();
        for process in &processes {
            if let Err(error) = process.kill() {
                log.warning(format!("cannot restart {} ({}): {error}", process.name, process.pid));
            }
        }
        !processes.is_empty()
    }
}
