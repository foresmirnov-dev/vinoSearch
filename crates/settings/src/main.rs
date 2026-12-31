//! The vinoSearch settings window. Asks the runner for its state over
//! `dev.vinosearch.Control1` and edits `config.toml`, which the runner re-reads.

mod control;
mod doctor;
mod integration;
mod portal;
mod updates;
mod window;

use std::process::ExitCode;

const USAGE: &str = "\
vinosearch-settings: vinoSearch settings and search window

Usage: vinosearch-settings [--page index|folders|file-types|search|security|model|hardware|integration|about]
       vinosearch-settings --search [QUERY]
       vinosearch-settings --similar FILE
       vinosearch-settings --version
       vinosearch-settings --remind [--install]
                              what the search service runs for update reminders
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => window::run(&vinosearch_shared::dbus::names().app_id, None),
        ["--page", page] => window::run(&vinosearch_shared::dbus::names().app_id, Some(page)),
        ["--search", ref query @ ..] => {
            let query = query.join(" ");
            let start = window::search::Start::Query(&query);
            window::search::run(&vinosearch_shared::dbus::names().app_id, start)
        }
        ["--similar", path] => {
            let start = window::search::Start::Similar(path);
            window::search::run(&vinosearch_shared::dbus::names().app_id, start)
        }
        ["--remind"] => updates::remind(false),
        ["--remind", "--install"] => updates::remind(true),
        ["-V" | "--version"] => {
            println!(
                "vinosearch-settings {}",
                vinosearch_shared::version::VERSION
            );
            ExitCode::SUCCESS
        }
        ["-h" | "--help"] => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
