//! Images the services hand the UI (cover art), decoded off the UI thread into `rune::Pixels`,
//! which the view draws with `El::pixels` and which can be shared between overlays.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rune::Pixels;

/// A decoded image. Equal when it's the same decode (pixels are compared by identity, not
/// content), so a state holding one compares cheaply.
#[derive(Clone)]
pub struct Art {
    pub pixels: Pixels,
    id: u64,
}

impl std::fmt::Debug for Art {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Art#{}", self.id)
    }
}

impl PartialEq for Art {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

/// The name `media.rs` uses for it.
#[derive(Debug, Clone, PartialEq)]
pub enum Image {
    Raster(Art),
}

impl Image {
    pub fn pixels(&self) -> &Pixels {
        match self {
            Image::Raster(art) => &art.pixels,
        }
    }
}

pub fn raster(width: u32, height: u32, rgba: Vec<u8>) -> Option<Art> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if width == 0 || height == 0 {
        return None;
    }
    let pixels = Pixels::new();
    pixels.set(width, height, rgba);
    Some(Art { pixels, id: NEXT.fetch_add(1, Ordering::Relaxed) })
}

/// PNG or JPEG bytes.
pub fn decode(bytes: &[u8]) -> Option<Art> {
    let rgba = ::image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = rgba.dimensions();
    raster(w, h, rgba.into_raw())
}

/// The theme icon `name`, a path to an image, or a `file://` URL. `extra_dir` is searched first.
pub fn by_name(name: &str, extra_dir: Option<&str>) -> Option<Image> {
    load(&path_for(name, extra_dir)?)
}

/// An image file: PNG or JPEG, or an SVG rasterised at a size that stays sharp as an icon.
pub fn load(path: &Path) -> Option<Image> {
    if path.extension().is_some_and(|e| e == "svg") {
        return svg(path, 96).map(Image::Raster);
    }
    let rgba = ::image::open(path).ok()?.to_rgba8();
    let (w, h) = rgba.dimensions();
    raster(w, h, rgba.into_raw()).map(Image::Raster)
}

/// An SVG file rasterised `px` across (its longer side), for theme icons that are drawn tinted.
pub fn svg(path: &Path, px: u32) -> Option<Art> {
    let bytes = std::fs::read(path).ok()?;
    let (w, h, rgba) = rune::image::svg_rgba(&bytes, px).ok()?;
    raster(w, h, rgba)
}

/// Where the theme icon `name` (or a path, or a `file://` URL) is. `extra_dir` is searched first
/// (a tray item's own icon directory); `-symbolic` is the fallback.
pub fn path_for(name: &str, extra_dir: Option<&str>) -> Option<PathBuf> {
    let name = name.strip_prefix("file://").unwrap_or(name);
    if Path::new(name).is_absolute() {
        return Path::new(name).exists().then(|| PathBuf::from(name));
    }
    find(name, extra_dir).or_else(|| find(&format!("{name}-symbolic"), extra_dir))
}

fn find(name: &str, extra_dir: Option<&str>) -> Option<PathBuf> {
    if let Some(dir) = extra_dir.filter(|d| !d.is_empty()) {
        for ext in ["svg", "png"] {
            let path = Path::new(dir).join(format!("{name}.{ext}"));
            if path.exists() {
                return Some(path);
            }
        }
    }
    let gtk = freedesktop_icons::default_theme_gtk();
    ["breeze-dark"].into_iter().chain(gtk.as_deref()).find_map(|theme| {
        freedesktop_icons::lookup(name).with_size(32).with_theme(theme).with_cache().find()
    })
}

/// `rgba` with its colour pulled `amount` (0–1) of the way to grey.
pub fn desaturate(mut rgba: Vec<u8>, amount: f32) -> Vec<u8> {
    for px in rgba.as_chunks_mut::<4>().0 {
        let [r, g, b] = [px[0], px[1], px[2]].map(f32::from);
        let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        for (c, v) in px[..3].iter_mut().zip([r, g, b]) {
            *c = (v + (lum - v) * amount).round() as u8;
        }
    }
    rgba
}
