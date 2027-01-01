//! Programs vinoSearch runs when they are installed, and the command that
//! installs the missing ones here.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, PartialEq)]
pub struct Program {
    pub name: &'static str,
    /// What it is needed for, as "install X for ...".
    pub purpose: &'static str,
    fedora: &'static str,
    debian: &'static str,
    arch: &'static str,
}

pub static HEIF_CONVERT: Program = Program {
    name: "heif-convert",
    purpose: "HEIC and AVIF photos",
    fedora: "libheif-tools",
    debian: "libheif-examples",
    arch: "libheif",
};

pub static RSVG_CONVERT: Program = Program {
    name: "rsvg-convert",
    purpose: "SVG files",
    fedora: "librsvg2-tools",
    debian: "librsvg2-bin",
    arch: "librsvg",
};

pub static PDFTOPPM: Program = Program {
    name: "pdftoppm",
    purpose: "scanned PDFs",
    fedora: "poppler-utils",
    debian: "poppler-utils",
    arch: "poppler",
};

/// Fedora's own repositories have ffmpeg-free; `ffmpeg` is RPM Fusion's.
pub static FFMPEG: Program = Program {
    name: "ffmpeg",
    purpose: "audio and video",
    fedora: "ffmpeg-free",
    debian: "ffmpeg",
    arch: "ffmpeg",
};

pub static WL_COPY: Program = Program {
    name: "wl-copy",
    purpose: "copying files from search results",
    fedora: "wl-clipboard",
    debian: "wl-clipboard",
    arch: "wl-clipboard",
};

pub static ALL: [&Program; 5] = [&HEIF_CONVERT, &RSVG_CONVERT, &PDFTOPPM, &FFMPEG, &WL_COPY];

pub fn named(name: &str) -> Option<&'static Program> {
    ALL.into_iter().find(|p| p.name == name)
}

/// The executable `name` in a folder of PATH.
pub fn on_path(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Installer {
    Dnf,
    RpmOstree,
    Apt,
    Pacman,
}

impl Installer {
    /// None for a distribution whose package names aren't known, or whose
    /// system image these can't add to.
    fn of(os_release: &str, ostree: bool) -> Option<Self> {
        let field = |key: &str| {
            os_release
                .lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
                .map(|v| v.trim_matches(['"', '\'']))
                .unwrap_or_default()
        };
        let id = field("ID");
        if ["steamos", "vanilla"].contains(&id) {
            return None;
        }
        let family = [id]
            .into_iter()
            .chain(field("ID_LIKE").split_whitespace())
            .find_map(|id| match id {
                "fedora" | "rhel" => Some(Self::Dnf),
                "debian" | "ubuntu" => Some(Self::Apt),
                "arch" => Some(Self::Pacman),
                _ => None,
            })?;
        match (family, ostree) {
            (Self::Dnf, true) => Some(Self::RpmOstree),
            (_, true) => None,
            (family, false) => Some(family),
        }
    }

    fn command(self, programs: &[&Program]) -> String {
        let (install, package): (_, fn(&Program) -> &'static str) = match self {
            Self::Dnf => ("sudo dnf install", |p| p.fedora),
            Self::RpmOstree => ("sudo rpm-ostree install", |p| p.fedora),
            Self::Apt => ("sudo apt install", |p| p.debian),
            Self::Pacman => ("sudo pacman -S --needed", |p| p.arch),
        };
        let packages: Vec<_> = programs.iter().map(|p| package(p)).collect();
        format!("{install} {}", packages.join(" "))
    }
}

/// The command that installs `programs` on this system. None where it isn't
/// known, and in the Flatpak, which can't run what the host has installed.
pub fn install_command(programs: &[&Program]) -> Option<String> {
    static HERE: OnceLock<Option<Installer>> = OnceLock::new();
    let here = HERE.get_or_init(|| {
        if crate::sandbox::flatpak_id().is_some() {
            return None;
        }
        let os_release = std::fs::read_to_string("/etc/os-release").ok()?;
        Installer::of(&os_release, Path::new("/run/ostree-booted").exists())
    });
    if programs.is_empty() {
        return None;
    }
    here.map(|i| i.command(programs))
}

/// "Install rsvg-convert for SVG files and ffmpeg for audio and video."
pub fn advice(programs: &[&Program]) -> String {
    let each: Vec<_> = programs
        .iter()
        .map(|p| format!("{} for {}", p.name, p.purpose))
        .collect();
    let list = match each.as_slice() {
        [] => return String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first}, and {second}"),
        [most @ .., last] => format!("{}, and {last}", most.join(", ")),
    };
    if crate::sandbox::flatpak_id().is_some() {
        format!("The Flatpak doesn't include {list}.")
    } else {
        format!("Install {list}.")
    }
}

/// `advice`, then the command where there is one: for a terminal.
pub fn advice_with_command(programs: &[&Program]) -> String {
    let advice = advice(programs);
    match install_command(programs) {
        Some(command) => format!("{advice} Run: {command}"),
        None => advice,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [&Program; 2] = [&HEIF_CONVERT, &RSVG_CONVERT];

    fn command(os_release: &str, ostree: bool) -> Option<String> {
        Installer::of(os_release, ostree).map(|i| i.command(&BOTH))
    }

    #[test]
    fn each_family_gets_its_own_command_and_package_names() {
        for (os_release, says) in [
            (
                "NAME=\"Fedora Linux\"\nID=fedora\n",
                "sudo dnf install libheif-tools librsvg2-tools",
            ),
            (
                "ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n",
                "sudo apt install libheif-examples librsvg2-bin",
            ),
            (
                "ID_LIKE=arch\nID=cachyos\n",
                "sudo pacman -S --needed libheif librsvg",
            ),
        ] {
            assert_eq!(command(os_release, false).as_deref(), Some(says));
        }
    }

    #[test]
    fn fedora_atomic_layers_its_packages() {
        assert_eq!(
            command("ID=fedora\n", true).as_deref(),
            Some("sudo rpm-ostree install libheif-tools librsvg2-tools")
        );
    }

    #[test]
    fn no_command_where_it_would_not_work() {
        for (os_release, ostree) in [
            ("ID=nixos\n", false),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                false,
            ),
            ("ID=steamos\nID_LIKE=arch\n", false),
            ("ID=endless\nID_LIKE=debian\n", true),
            ("", false),
        ] {
            assert_eq!(command(os_release, ostree), None, "{os_release}");
        }
    }

    #[test]
    fn a_program_is_found_by_the_name_the_service_sends() {
        for p in ALL {
            assert_eq!(named(p.name), Some(p));
        }
        assert_eq!(named("from-a-newer-service"), None);
    }

    #[test]
    fn advice_names_each_program_and_what_it_is_for() {
        assert_eq!(
            advice(&[&RSVG_CONVERT]),
            "Install rsvg-convert for SVG files."
        );
        assert_eq!(
            advice(&[&HEIF_CONVERT, &RSVG_CONVERT, &FFMPEG]),
            "Install heif-convert for HEIC and AVIF photos, rsvg-convert for SVG files, and ffmpeg for audio and video."
        );
    }
}
