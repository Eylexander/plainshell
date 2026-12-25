//! The ways in which the app can have been installed.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::Error;

/// A kind of package that can be replaced by a newer one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    /// For Windows.
    Msi,
    /// For Arch Linux and systems based on it.
    Pacman,
}

impl Package {
    /// How this copy of the app was installed. Nothing for one that was only unpacked or built.
    pub fn of_this_copy() -> Option<Self> {
        // Set while building the package, because nothing else ever contains that program.
        if option_env!("PLAINSHELL_PACKAGE") == Some("pacman") {
            return Some(Self::Pacman);
        }
        let program = std::env::current_exe().ok()?;
        is_same(program.parent()?, &installed_by_msi()?).then_some(Self::Msi)
    }

    /// What its files are listed under.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Msi => "windows-x64-msi",
            Self::Pacman => "arch-x86_64",
        }
    }

    /// Installs a file while the app is open, where that is possible. The system may ask the user
    /// for permission, so this can take long.
    pub fn install(self, file: &Path) -> Result<(), Error> {
        match self {
            // Windows cannot replace a program that runs.
            Self::Msi => Ok(()),
            Self::Pacman => {
                let mut command = Command::new("pkexec");
                command
                    .args(["pacman", "-U", "--noconfirm", "--"])
                    .arg(file);
                run(command, file)
            }
        }
    }

    /// What to start as the last thing before the app closes, if it is not installed yet. It
    /// opens the new version too.
    pub fn installer(self, file: &Path) -> Option<Command> {
        match self {
            Self::Msi => {
                let windows = std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into());
                let program = PathBuf::from(windows).join("System32").join("msiexec.exe");
                let mut command = Command::new(program);
                // Shows its progress and any problem, but asks nothing.
                command.arg("/i").arg(file).args(["/qb!", "/norestart"]);
                Some(command)
            }
            Self::Pacman => None,
        }
    }
}

fn run(mut command: Command, file: &Path) -> Result<(), Error> {
    let by_hand = |why: &str| {
        let file = file.display();
        Error::Install(format!(
            "{why}. You can install it yourself: sudo pacman -U '{file}'"
        ))
    };
    let output = command
        .stdin(Stdio::null())
        .output()
        .map_err(|error| by_hand(&error.to_string()))?;
    match output.status.code() {
        Some(0) => Ok(()),
        // Of `pkexec`: the user closed its question.
        Some(126) => Err(Error::Declined),
        Some(127) => Err(by_hand("the system could not ask for your permission")),
        _ => {
            let text = String::from_utf8_lossy(&output.stderr);
            let error = text.lines().find_map(|line| line.strip_prefix("error: "));
            Err(by_hand(
                error.unwrap_or("pacman failed").trim_end_matches('.'),
            ))
        }
    }
}

/// The folder that the installer for Windows used.
#[cfg(windows)]
fn installed_by_msi() -> Option<PathBuf> {
    let key = windows_registry::CURRENT_USER.open("Software\\Plainshell");
    Some(key.ok()?.get_string("Folder").ok()?.into())
}

#[cfg(not(windows))]
fn installed_by_msi() -> Option<PathBuf> {
    None
}

fn is_same(one: &Path, other: &Path) -> bool {
    match (one.canonicalize(), other.canonicalize()) {
        (Ok(one), Ok(other)) => one == other,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_copy_was_not_installed() {
        assert_eq!(Package::of_this_copy(), None);
    }

    #[test]
    fn folders_are_the_same_however_they_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("App");
        std::fs::create_dir(&folder).unwrap();
        assert!(is_same(&folder, &dir.path().join("App").join(".")));
        assert!(!is_same(&folder, dir.path()));
        assert!(!is_same(&folder, &dir.path().join("gone")));
        #[cfg(windows)]
        assert!(is_same(&folder, &dir.path().join("APP\\")));
    }

    #[test]
    fn windows_installs_after_the_app_closed() {
        let file = Path::new("C:\\A folder\\app.msi");
        assert!(Package::Msi.install(file).is_ok());
        let command = Package::Msi.installer(file).unwrap();
        let program = command.get_program().to_string_lossy().to_lowercase();
        assert!(program.ends_with("msiexec.exe"), "{program}");
        let arguments: Vec<_> = command.get_args().collect();
        assert_eq!(arguments[..2], ["/i".as_ref(), file.as_os_str()]);
        assert!(Package::Pacman.installer(file).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn answers_of_the_package_manager() {
        let try_with = |script: &str| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            run(command, Path::new("/tmp/app.pkg.tar.zst"))
        };
        assert!(try_with("exit 0").is_ok());
        assert!(matches!(try_with("exit 126"), Err(Error::Declined)));
        let text = try_with("exit 127").unwrap_err().to_string();
        assert!(text.contains("permission"), "{text}");
        let text = try_with("echo 'error: no space left.' >&2; exit 1");
        assert_eq!(
            text.unwrap_err().to_string(),
            "The update could not be installed: no space left. You can install it yourself: \
             sudo pacman -U '/tmp/app.pkg.tar.zst'"
        );
        let text = run(Command::new("no-such-program"), Path::new("/a")).unwrap_err();
        assert!(matches!(text, Error::Install(_)), "{text}");
    }
}
