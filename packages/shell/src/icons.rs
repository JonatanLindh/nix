//! The shell's icons (`assets/icons.json`, from Quickshell's Icons.qml): 24×24 SVG paths in four
//! layers, `stroke` and `fill` plus "faint" variants drawn at reduced opacity.
//!
//! Each becomes a rune [`Icon`] drawn in `currentColor`, so `icon(..).color(c)` tints it and the
//! faint layers keep their opacity under the tint. Built once and leaked: rune wants
//! `&'static Icon`, and the set is fixed.

use std::collections::HashMap;
use std::sync::LazyLock;

use rune::{El, Icon};
use serde::Deserialize;

/// Stroke width in 24-unit icon space.
const STROKE_WIDTH: f32 = 1.9;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Paths {
    #[serde(default)]
    stroke: String,
    #[serde(default)]
    fill: String,
    #[serde(default)]
    stroke_faint: String,
    #[serde(default)]
    fill_faint: String,
}

impl Paths {
    fn body(&self) -> String {
        let stroke = format!(
            r#"fill="none" stroke="currentColor" stroke-width="{STROKE_WIDTH}" stroke-linecap="round" stroke-linejoin="round""#
        );
        // Same order as Icon.qml: faint fill, faint stroke, fill, stroke.
        [
            (&self.fill_faint, r#"fill="currentColor" fill-opacity="0.45""#.to_string()),
            (&self.stroke_faint, format!(r#"{stroke} stroke-opacity="0.3""#)),
            (&self.fill, r#"fill="currentColor""#.to_string()),
            (&self.stroke, stroke),
        ]
        .iter()
        .filter(|(d, _)| !d.is_empty())
        .map(|(d, attrs)| format!(r#"<path d="{d}" {attrs}/>"#))
        .collect()
    }
}

static ICONS: LazyLock<HashMap<String, &'static Icon>> = LazyLock::new(|| {
    let paths: HashMap<String, Paths> =
        serde_json::from_str(include_str!("../assets/icons.json")).expect("icons.json");
    paths
        .into_iter()
        .map(|(name, p)| {
            let name: &'static str = Box::leak(name.into_boxed_str());
            let body: &'static str = Box::leak(p.body().into_boxed_str());
            (name.to_string(), &*Box::leak(Box::new(Icon { name, view: 24.0, body })))
        })
        .collect()
});

/// Icon `name`, `size` points square, tinted with `.color(..)`.
pub fn icon(name: &str, size: f32) -> El {
    match ICONS.get(name) {
        Some(i) => rune::icon(i, size),
        None => {
            eprintln!("shell: no icon {name:?}");
            rune::el().size(size, size)
        }
    }
}
