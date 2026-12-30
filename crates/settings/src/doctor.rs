//! What `vinosearch doctor` reports: the NPU, its driver, the OpenVINO
//! runtime and a probe model run on the configured device. Run as a separate
//! process, as the CLI does it, so this window never loads OpenVINO.

use std::process::Command;
use std::sync::{Arc, Mutex};

use vino_ui::eframe::egui;

use crate::integration::vinosearch;

#[derive(Clone, Debug, Default)]
pub struct State {
    pub running: bool,
    pub report: Option<Report>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Every check passed, the probe included.
    pub ok: bool,
    /// (label, value) per line doctor printed.
    pub lines: Vec<(String, String)>,
    /// Why it stopped early (runtime missing, ...), from stderr.
    pub error: Option<String>,
}

pub fn run(state: Arc<Mutex<State>>, ctx: &egui::Context) {
    state.lock().unwrap_or_else(|e| e.into_inner()).running = true;
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let report = match Command::new(vinosearch()).arg("doctor").output() {
            Ok(out) => from_output(
                out.status.success(),
                &String::from_utf8_lossy(&out.stdout),
                &String::from_utf8_lossy(&out.stderr),
            ),
            Err(e) => Report {
                ok: false,
                lines: Vec::new(),
                error: Some(format!("Could not run vinosearch: {e}")),
            },
        };
        *state.lock().unwrap_or_else(|e| e.into_inner()) = State {
            running: false,
            report: Some(report),
        };
        ctx.request_repaint();
    });
}

fn is_driver_warning(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with("MESA: warning:") || trimmed.starts_with("=== Rusticl warning:")
}

fn from_output(ok: bool, stdout: &str, stderr: &str) -> Report {
    let error = if ok {
        None
    } else {
        let filtered = stderr
            .lines()
            .filter(|l| !is_driver_warning(l))
            .map(|l| l.strip_prefix("error: ").unwrap_or(l))
            .filter(|l| !l.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let chosen = filtered.trim();
        (!chosen.is_empty()).then(|| chosen.to_owned())
    };
    Report {
        ok,
        lines: parse(stdout),
        error,
    }
}

/// `key:   value` lines, with doctor's keys as the window's labels.
fn parse(stdout: &str) -> Vec<(String, String)> {
    stdout
        .lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            let label = match key.trim() {
                "npu" => "NPU",
                "driver" => "Driver",
                "compiler" => "NPU compiler",
                "ceiling" => "Newest supported",
                "warning" => "Warning",
                "prefix" => "Runtime",
                "installed" => "Installed",
                "loaded" => "Loaded",
                "devices" => "Devices",
                "probe" => "Probe",
                "parity" => "Parity",
                "log" => "Service log",
                other => other,
            };
            let value = match key.trim() {
                "installed" => version_only(value.trim()),
                _ => value.trim(),
            };
            Some((format!("{label}:"), value.to_owned()))
        })
        .collect()
}

/// `OpenVINO 2026.4.1` of `OpenVINO 2026.4.1 (pypi/openvino/<wheel>)`.
fn version_only(installed: &str) -> &str {
    installed.split(" (").next().unwrap_or(installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctor_lines_become_labelled_rows() {
        let out = "npu:       none\ndriver:    none\nprefix:    /h/.local/lib/vinosearch/openvino\n\
                   probe:     ok on CPU (compile 27 ms, infer 456 us)\n\
                   installed: OpenVINO 2026.4.1 (pypi/openvino/openvino-2026.4.1.whl)\n";
        let lines = parse(out);
        assert_eq!(lines[0], ("NPU:".into(), "none".into()));
        assert_eq!(
            lines[2],
            (
                "Runtime:".into(),
                "/h/.local/lib/vinosearch/openvino".into()
            )
        );
        assert_eq!(
            lines[3],
            (
                "Probe:".into(),
                "ok on CPU (compile 27 ms, infer 456 us)".into()
            )
        );
        assert_eq!(lines[4], ("Installed:".into(), "OpenVINO 2026.4.1".into()));
    }

    #[test]
    fn stderr_driver_warnings_on_success_are_not_reported_as_problems() {
        let stderr = "MESA: warning: Support for this platform is experimental with Xe KMD.\n\
                      === Rusticl warning: Patched Mesa libclc not detected. ===\n";
        let report = from_output(true, "npu: 0x7d1d\n", stderr);
        assert!(report.ok);
        assert_eq!(report.error, None);
        assert_eq!(report.lines, [("NPU:".into(), "0x7d1d".into())]);
    }

    #[test]
    fn failure_strips_driver_warnings_and_keeps_real_error() {
        let stderr = "MESA: warning: Support for this platform is experimental with Xe KMD.\n\
                      === Rusticl warning: Patched Mesa libclc not detected. ===\n\
                      error: runtime missing\n";
        let report = from_output(false, "", stderr);
        assert!(!report.ok);
        assert_eq!(report.error.as_deref(), Some("runtime missing"));
    }

    #[test]
    fn failed_doctor_with_only_driver_warnings_leaves_error_empty() {
        let stderr = "MESA: warning: Support for this platform is experimental with Xe KMD.\n\
                      === Rusticl warning: Patched Mesa libclc not detected. ===\n";
        let report = from_output(false, "probe: failed on NPU\n", stderr);
        assert!(!report.ok);
        assert_eq!(report.error, None);
        assert_eq!(report.lines, [("Probe:".into(), "failed on NPU".into())]);
    }
}
