//! Gives the program its name, and on Windows its icon and the details that Explorer shows.

use std::{env, error::Error, fs, path::Path};

/// The name of the app. The installer reads it from the finished program. Only the entry in the
/// system's store of passwords, in the vault's `remember.rs`, has it as well.
const NAME: &str = "Plainshell";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-env=APP_NAME={NAME}");
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }
    let icon = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("../../packaging/icon.ico");
    println!("cargo::rerun-if-changed={}", icon.display());
    let icon = icon.display().to_string().replace('\\', "/");
    let version = env::var("CARGO_PKG_VERSION")?;
    let number = |part| env::var(format!("CARGO_PKG_VERSION_{part}"));
    let numbers = format!(
        "{},{},{},0",
        number("MAJOR")?,
        number("MINOR")?,
        number("PATCH")?
    );
    let description = env::var("CARGO_PKG_DESCRIPTION")?;
    // The window takes its icon from number 1. 0x409 is English, and 1200 is Unicode.
    let resources = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "ProductName", "{NAME}"
      VALUE "FileDescription", "{NAME}"
      VALUE "Comments", "{description}"
      VALUE "ProductVersion", "{version}"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "plainshell"
      VALUE "OriginalFilename", "plainshell.exe"
      VALUE "LegalCopyright", "Free software under the GNU General Public License, version 3"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let file = Path::new(&env::var("OUT_DIR")?).join("app.rc");
    fs::write(&file, resources)?;
    embed_resource::compile(file, embed_resource::NONE).manifest_required()?;
    Ok(())
}
