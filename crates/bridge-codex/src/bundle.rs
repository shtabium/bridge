//! Validate the packaged injection asset before any Desktop work.
use std::{io::Read, path::Path};
pub fn validate(source: &str) -> Result<(), String> {
    if source.is_empty() {
        return Err("Injection bundle is empty; no Desktop changes were made".into());
    }
    Ok(())
}
pub fn read(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|_| "Bridge-owned injection asset missing beside executable")?;
    let mut source = String::new();
    file.read_to_string(&mut source)
        .map_err(|_| "Injection bundle is not valid UTF-8")?;
    validate(&source)?;
    Ok(source)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packaged_asset_requires_nonempty_utf8_without_an_artificial_size_ceiling() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("bridge-inject.js");
        assert!(read(&path).is_err());
        std::fs::write(&path, []).unwrap();
        assert!(read(&path).is_err());
        // Regression: a valid asset beyond the former 2 MiB ceiling loads.
        let source = "x".repeat(2 * 1024 * 1024 + 1);
        std::fs::write(&path, &source).unwrap();
        assert_eq!(read(&path).unwrap(), source);
        std::fs::write(&path, [0xff]).unwrap();
        assert!(read(&path).is_err());
    }
}
