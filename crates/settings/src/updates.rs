//! How this install takes a release, for About's Update button and for the
//! daily reminder the search service runs as `vinosearch-settings --remind`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use vino_ui::App;
use vino_ui::update::{Daily, Updater};
use vinosearch_shared::config::{self, Config};
use vinosearch_shared::dbus::names;
use vinosearch_shared::sandbox;
use vinosearch_shared::version::VERSION;

use crate::integration;

/// A command that installs the release named by `VINO_UPDATE_TAG` over the
/// same kind of install, never another.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Upgrade {
    /// For the button, whose window outlives the service's restart.
    asked: Vec<String>,
    /// For the service, which the update restarts.
    unasked: Vec<String>,
    /// A system-wide Flatpak: the host may ask for an administrator's password.
    asks_for_password: bool,
}

/// `None` where there is nothing to run: a build from source, or a Flatpak
/// built here.
fn upgrade() -> Option<Upgrade> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    if sandbox::flatpak_id().is_some() {
        let release =
            sandbox::info_value("Instance", "branch").as_deref() == Some(sandbox::RELEASE_BRANCH);
        let app_path = sandbox::info_value("Instance", "app-path").unwrap_or_default();
        let vinosearch = integration::vinosearch();
        return release.then(|| flatpak(&vinosearch, Path::new(&app_path), &home));
    }
    let script = home.join(".local/bin/vinosearch-upgrade");
    (VERSION != "dev" && script.is_file()).then(|| native(&script))
}

/// The update ends by restarting the service, which stops everything started
/// from it, and systemd-run passes no environment on.
const OUTSIDE_THE_SERVICE: &str = r#"exec systemd-run --user --quiet --collect --wait \
--setenv=VINO_UPDATE_TAG="$VINO_UPDATE_TAG" --setenv=VINO_UPDATE_UNATTENDED=1 "$0""#;

fn flatpak(vinosearch: &Path, app_path: &Path, home: &Path) -> Upgrade {
    let real_home = home.canonicalize().unwrap_or_else(|_| home.to_owned());
    let command = vec![
        vinosearch.to_string_lossy().into_owned(),
        "flatpak-update".into(),
    ];
    Upgrade {
        asked: command.clone(),
        // The service starts `--remind` with `flatpak run`, a sandbox of its
        // own that its restart leaves alone.
        unasked: command,
        asks_for_password: !app_path.starts_with(home) && !app_path.starts_with(real_home),
    }
}

fn native(script: &Path) -> Upgrade {
    let script = script.to_string_lossy();
    Upgrade {
        asked: vec![script.clone().into_owned()],
        unasked: ["sh", "-c", OUTSIDE_THE_SERVICE, &script]
            .map(str::to_owned)
            .into(),
        asks_for_password: false,
    }
}

/// About's Updates row. Without a command it links to the release.
pub fn updater() -> Updater {
    let updater = Updater::new(App::Search, VERSION);
    match upgrade() {
        Some(upgrade) if upgrade.asks_for_password => {
            updater.with_command(upgrade.asked).asking_for_password()
        }
        Some(upgrade) => updater.with_command(upgrade.asked),
        None => updater,
    }
}

/// One look, at GitHub at most once a day. `idle`: nothing is being indexed,
/// so an automatic update may restart the service.
pub fn remind(idle: bool) -> ExitCode {
    let config = config::default_path()
        .and_then(|path| Config::load(&path))
        .unwrap_or_default();
    if !config.update_reminders() {
        return ExitCode::SUCCESS;
    }
    let daily = Daily::new(App::Search);
    let Some(tag) = daily.look(App::Search, VERSION) else {
        return ExitCode::SUCCESS;
    };
    let unasked = upgrade()
        .filter(|upgrade| config.auto_update() && !upgrade.asks_for_password)
        .map(|upgrade| upgrade.unasked);
    if let Some(command) = unasked {
        // Not now, but at a later look: nothing to tell the user yet.
        if !idle {
            return ExitCode::SUCCESS;
        }
        if daily.first_try(&tag) {
            match daily.install_unasked(&command, &tag) {
                Ok(()) => return ExitCode::SUCCESS,
                Err(why) => eprintln!("couldn't install {tag}: {why}"),
            }
        }
    }
    if daily.first_notice(&tag)
        && let Err(e) = zbus::block_on(notify(&tag))
    {
        eprintln!("couldn't show the update notification: {e}");
    }
    ExitCode::SUCCESS
}

async fn notify(tag: &str) -> zbus::Result<()> {
    let app_id = names().app_id.as_str();
    let hints: HashMap<&str, zbus::Variant> = HashMap::from([
        ("desktop-entry", zbus::Variant::from(app_id)),
        ("urgency", zbus::Variant::from(0u8)),
    ]);
    zbus::Connection::session()
        .await?
        .call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(
                "vinoSearch",
                0u32,
                app_id,
                format!("vinoSearch {tag} is available"),
                "See what's new and update in Settings, About.",
                Vec::<&str>::new(),
                hints,
                -1i32,
            ),
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_automatic_update_runs_outside_what_it_restarts() {
        let home = Path::new("/home/k");
        let release = native(&home.join(".local/bin/vinosearch-upgrade"));
        assert!(release.unasked[2].contains("systemd-run --user"));
        assert_eq!(release.unasked[3], release.asked[0]);
        assert!(!release.asks_for_password);
        let bundle = flatpak(
            Path::new("/app/bin/vinosearch"),
            Path::new("/home/k/.local/share/flatpak/app/x/files"),
            home,
        );
        assert_eq!(bundle.unasked, ["/app/bin/vinosearch", "flatpak-update"]);
        assert!(!bundle.asks_for_password);
    }

    #[test]
    fn the_shell_hands_the_tag_and_the_script_to_systemd_run() {
        let dir = std::env::temp_dir().join(format!("vinosearch-updates-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("systemd-run");
        std::fs::write(&fake, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let command = native(Path::new("/home/k/my bin/vinosearch-upgrade")).unasked;
        let out = std::process::Command::new(&command[0])
            .args(&command[1..])
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("VINO_UPDATE_TAG", "v99")
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let args = String::from_utf8(out.stdout).unwrap();
        let args: Vec<_> = args.lines().collect();
        assert!(args.contains(&"--setenv=VINO_UPDATE_TAG=v99"), "{args:?}");
        assert_eq!(args.last(), Some(&"/home/k/my bin/vinosearch-upgrade"));
    }

    #[test]
    fn a_system_wide_flatpak_may_ask_for_a_password() {
        for path in ["/var/lib/flatpak/app/x/files", ""] {
            let upgrade = flatpak(Path::new("v"), Path::new(path), Path::new("/home/k"));
            assert!(upgrade.asks_for_password, "{path}");
        }
    }

    #[test]
    fn a_build_from_source_has_nothing_to_run() {
        // The release workflow runs the tests stamped.
        if option_env!("VINOSEARCH_VERSION").is_some() {
            return;
        }
        assert_eq!(VERSION, "dev");
        assert_eq!(upgrade(), None);
    }
}
