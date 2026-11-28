//! Shared lookup for optional runtime assets. Nothing here depends on a GPU or audio device.

use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use image::{ImageFormat, ImageReader, Limits, RgbaImage};

const MAX_TEXTURE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_IMAGE_EDGE: u32 = 4096;

/// A working-directory override wins over assets distributed alongside the executable.
pub(crate) fn asset_roots() -> Vec<PathBuf> {
    let mut roots = Vec::with_capacity(2);
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.join("assets"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let root = dir.join("assets");
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    roots
}

/// Check both length and file type, and bound the actual read even if the file grows.
pub(crate) fn read_bounded(path: &Path, limit: u64) -> Option<Vec<u8>> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (!bytes.is_empty() && bytes.len() as u64 <= limit).then_some(bytes)
}

pub(crate) fn decode_texture(bytes: &[u8]) -> Option<RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    if !matches!(reader.format(), Some(ImageFormat::Png | ImageFormat::Jpeg)) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_EDGE);
    limits.max_image_height = Some(MAX_IMAGE_EDGE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    (image.width() != 0 && image.height() != 0).then(|| image.into_rgba8())
}

/// Keep trying lower priority candidates when a file can't be read, decoded, or used.
pub(crate) fn texture<T>(
    roots: &[PathBuf],
    stem: &str,
    mut prepare: impl FnMut(RgbaImage) -> Option<T>,
) -> Option<T> {
    for root in roots {
        let dir = root.join("textures");
        for ext in ["png", "jpg", "jpeg"] {
            if let Some(value) = read_bounded(&dir.join(format!("{stem}.{ext}")), MAX_TEXTURE_BYTES)
                .and_then(|bytes| decode_texture(&bytes))
                .and_then(&mut prepare)
            {
                return Some(value);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_texture_is_ignored() {
        assert!(decode_texture(b"not a texture").is_none());
        assert!(decode_texture(b"\x89PNG\r\n\x1a\n").is_none());
    }
}
