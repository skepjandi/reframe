//! The file dialogs of the Linux desktop. Qt reaches them through `xdg-desktop-portal`, by a plug-in that it
//! loads by itself only inside of Flatpak and Snap. Where nothing answers, that plug-in shows no dialog at
//! all, so it is asked for only where the desktop has one.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const THEME: &str = "QT_QPA_PLATFORMTHEME";
const PORTAL: &str = "xdgdesktopportal";
const SERVICE: &str = "dbus-1/services/org.freedesktop.portal.Desktop.service";
const BACKENDS: &str = "xdg-desktop-portal/portals";

type Variable<'a> = &'a dyn Fn(&str) -> Option<OsString>;

fn has_file_dialogs(data: &Path) -> bool {
    let entries = std::fs::read_dir(data.join(BACKENDS)).into_iter().flatten();
    entries.flatten().any(|entry| {
        let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
        text.contains("org.freedesktop.impl.portal.FileChooser")
    })
}

/// The platform theme to set before Qt starts. `None` when the user chose one, or there are no dialogs to use.
pub fn theme(variable: Variable) -> Option<&'static str> {
    if variable(THEME).is_some_and(|theme| !theme.is_empty()) {
        return None;
    }
    let bus = variable("DBUS_SESSION_BUS_ADDRESS").is_some()
        || variable("XDG_RUNTIME_DIR").is_some_and(|dir| Path::new(&dir).join("bus").exists());
    let data = variable("XDG_DATA_DIRS").filter(|dirs| !dirs.is_empty());
    let data = data.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut folders: Vec<PathBuf> = std::env::split_paths(&data).collect();
    // The start script of an AppImage can put its own folder in place of these.
    folders.push("/usr/share".into());
    let there = folders.iter().any(|folder| folder.join(SERVICE).is_file());
    (bus && there && folders.iter().any(|folder| has_file_dialogs(folder))).then_some(PORTAL)
}

/// Whether the file dialogs are those of the system. The ones of Qt Quick cannot make a folder.
pub fn has_native_dialogs() -> bool {
    !cfg!(target_os = "linux") || std::env::var(THEME).is_ok_and(|theme| theme.contains(PORTAL))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_portal_is_used_only_where_it_answers() {
        let data = tempfile::tempdir().unwrap();
        let theme_with = |variables: &[(&str, &str)]| {
            let variables = variables.to_vec();
            theme(&move |name: &str| {
                let found = variables.iter().find(|(known, _)| *known == name);
                found.map(|(_, value)| value.into())
            })
        };
        let folder = data.path().to_str().unwrap();
        let bus = ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1/bus");
        let desktop = [("XDG_DATA_DIRS", folder), bus];
        let service = data.path().join(SERVICE);
        std::fs::create_dir_all(service.parent().unwrap()).unwrap();
        std::fs::write(service, "[D-BUS Service]").unwrap();
        let backends = data.path().join(BACKENDS);
        std::fs::create_dir_all(&backends).unwrap();
        std::fs::write(
            backends.join("kde.portal"),
            "[portal]\nInterfaces=org.freedesktop.impl.portal.FileChooser;",
        )
        .unwrap();
        assert_eq!(theme_with(&desktop), Some(PORTAL));
        let mut chosen = desktop.to_vec();
        chosen.push((THEME, "qt6ct"));
        assert_eq!(theme_with(&chosen), None, "the user's choice stays");
        assert_eq!(theme_with(&[("XDG_DATA_DIRS", folder)]), None, "no bus");
    }
}
