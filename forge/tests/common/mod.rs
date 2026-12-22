use std::error::Error;
use std::path::PathBuf;

use zenith_forge::{FETCH_HINT, HDRI, HELMET};
use zenith_headless::default_asset_root;

pub fn require_assets() -> Result<(), Box<dyn Error>> {
    for path in [HDRI, HELMET] {
        let file: PathBuf = default_asset_root().join(path);
        if !file.is_file() {
            return Err(format!("{} is missing; {FETCH_HINT}", file.display()).into());
        }
    }
    Ok(())
}
