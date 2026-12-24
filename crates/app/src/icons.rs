//! The icons that are built into the app.

use std::borrow::Cow;

use gpui_kit::{
    AssetSource, Result, SharedString,
    assets::{self, icon_assets},
};

icon_assets!(
    Extra,
    [CornerLeftUp, Download, FolderPlus, FolderSymlink, Upload]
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
