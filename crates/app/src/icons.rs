//! The icons that are built into the app.

use std::borrow::Cow;

use gpui_kit::{
    AssetSource, Result, SharedString,
    assets::{self, icon_assets},
};

icon_assets!(
    Extra,
    [
        Code,
        CornerLeftUp,
        Download,
        FolderPlus,
        FolderSymlink,
        KeyRound,
        Lock,
        RotateCcw,
        Server,
        TextCursorInput,
        Type,
        Upload
    ]
);

/// The toolkit's usual icons, and the few others that the app shows.
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Extra.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = assets::Assets.list(path)?;
        paths.extend(Extra.list(path)?);
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::*;

    /// Collects the file names of the icons that the code below `folder` uses.
    fn used(folder: &Path, icons: &mut Vec<String>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                used(&path, icons);
                continue;
            }
            let code = fs::read_to_string(&path).unwrap();
            for part in code.split("IconName::").skip(1) {
                let mut file = String::new();
                for letter in part.chars().take_while(char::is_ascii_alphanumeric) {
                    if !letter.is_ascii_lowercase() && !file.is_empty() {
                        file.push('-');
                    }
                    file.push(letter.to_ascii_lowercase());
                }
                if !file.is_empty() {
                    icons.push(file);
                }
            }
        }
    }

    /// An icon that is not built in leaves an empty space, without an error.
    #[test]
    fn every_icon_in_use_is_built_in() {
        let mut icons = vec![];
        used(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut icons,
        );
        assert!(icons.len() > 10, "found only {icons:?}");
        icons.retain(|icon| {
            let found = Icons.load(&format!("icons/{icon}.svg"));
            !matches!(found, Ok(Some(_)))
        });
        assert!(icons.is_empty(), "not built in: {icons:?}");
    }
}
