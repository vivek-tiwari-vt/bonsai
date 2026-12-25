//! Only launch entries in the operator's catalog. Agent input is never shell code.
use serde::Deserialize;
use std::{
    env, fs,
    io::{self, Error, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Native,
    Flatpak,
    Nix,
    Appimage,
    Wine,
    Proton,
    Assistant,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub name: String,
    kind: Kind,
    target: String,
}

pub fn load(path: PathBuf) -> io::Result<Vec<App>> {
    let apps: Vec<App> = serde_json::from_slice(&fs::read(path)?)?;
    if apps.len() > 100
        || apps.iter().any(|a| {
            a.name.trim().is_empty()
                || a.target.is_empty()
                || a.target.starts_with('-')
                || a.target.chars().any(char::is_control)
        })
    {
        return Err(Error::other("invalid application catalog"));
    }
    Ok(apps)
}

impl App {
    pub fn assistant(&self) -> bool {
        matches!(self.kind, Kind::Assistant)
    }

    fn command(&self) -> Command {
        let (program, prefix): (&str, &[&str]) = match self.kind {
            Kind::Native | Kind::Appimage | Kind::Assistant => (&self.target, &[]),
            Kind::Flatpak => ("flatpak", &["run", "--user"]),
            Kind::Nix => ("nix", &["run", "--no-write-lock-file"]),
            Kind::Wine => ("wine", &[]),
            Kind::Proton => ("proton", &["run"]),
        };
        let mut cmd = Command::new(program);
        if !matches!(self.kind, Kind::Native | Kind::Appimage | Kind::Assistant) {
            cmd.args(prefix).arg(&self.target);
        }
        // Keep desktop session variables but never forward the operator's entire environment.
        cmd.env_clear();
        for key in [
            "HOME",
            "PATH",
            "LANG",
            "USER",
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "DBUS_SESSION_BUS_ADDRESS",
            "WINEPREFIX",
            "STEAM_COMPAT_DATA_PATH",
            "STEAM_COMPAT_CLIENT_INSTALL_PATH",
        ] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd
    }

    pub fn launch(&self, query: &str) -> io::Result<()> {
        if self.assistant() && query.trim().is_empty() {
            return Err(Error::other("enter a task first"));
        }
        let mut cmd = self.command();
        let mut child = cmd
            .stdin(if self.assistant() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .spawn()?;
        let mut stdin = child.stdin.take();
        std::thread::spawn(move || {
            if let Err(e) = child.wait() {
                eprintln!("failed to reap application: {e}");
            }
        });
        if let Some(input) = stdin.as_mut() {
            writeln!(input, "{query}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn programs_receive_exact_targets() {
        for (kind, exe, args) in [
            (Kind::Flatpak, "flatpak", vec!["run", "--user", "app"]),
            (Kind::Nix, "nix", vec!["run", "--no-write-lock-file", "app"]),
            (Kind::Wine, "wine", vec!["app"]),
            (Kind::Proton, "proton", vec!["run", "app"]),
            (Kind::Appimage, "app", vec![]),
            (Kind::Native, "app", vec![]),
        ] {
            let cmd = App {
                name: "Test".into(),
                target: "app".into(),
                kind,
            }
            .command();
            assert_eq!(cmd.get_program(), exe);
            assert_eq!(cmd.get_args().collect::<Vec<_>>(), args);
        }
    }
}
