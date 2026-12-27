//! Runs `vinosearch-settings --remind` every hour while `update_reminders` is
//! on. The settings program looks at GitHub (once a day), notifies and
//! installs; this crate only says when.

use crate::service::krunner::launch_settings;
use crate::service::worker::Status;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use vinosearch_shared::config::Config;

/// Once login has settled.
const FIRST: Duration = Duration::from_secs(60);
/// A daily timer would miss its hour on a laptop that sleeps.
const EVERY: Duration = Duration::from_secs(60 * 60);

pub fn spawn(config: PathBuf, status: Arc<Status>) {
    std::thread::spawn(move || {
        std::thread::sleep(FIRST);
        loop {
            // A file that doesn't parse just now is read again next hour.
            if let Some(args) = Config::load(&config)
                .ok()
                .and_then(|config| arguments(&config, status.indexing()))
            {
                launch_settings(args);
            }
            std::thread::sleep(EVERY);
        }
    });
}

/// `None` while reminders are off: nothing is started and nothing goes online.
fn arguments(config: &Config, indexing: bool) -> Option<&'static [&'static str]> {
    config.update_reminders().then_some(if indexing {
        &["--remind"]
    } else {
        &["--remind", "--install"]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_runs_until_reminders_are_on() {
        assert_eq!(arguments(&Config::default(), false), None);
    }

    #[test]
    fn an_update_never_interrupts_indexing() {
        let config = Config {
            update_reminders: Some(true),
            auto_update: Some(true),
            ..Config::default()
        };
        assert_eq!(arguments(&config, true), Some(&["--remind"][..]));
        assert_eq!(
            arguments(&config, false),
            Some(&["--remind", "--install"][..])
        );
    }
}
