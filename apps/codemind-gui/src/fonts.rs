//! System font fallbacks.
//!
//! The fonts bundled with egui cover Latin text and a set of icons but not
//! common symbols that models write (arrows, check marks, box drawing…), and
//! they have no bold face. Here we add, when present, system fonts as
//! fallbacks and a real bold face. Nothing is required: missing fonts only
//! mean the bundled ones are used.

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

static BOLD: OnceLock<bool> = OnceLock::new();

/// Family for bold text (falls back to the proportional family).
pub fn bold_family() -> FontFamily {
    if BOLD.get().copied().unwrap_or(false) {
        FontFamily::Name("bold".into())
    } else {
        FontFamily::Proportional
    }
}

const SYMBOL_FILES: &[&str] =
    &["DejaVuSans.ttf", "NotoSansSymbols2-Regular.ttf", "NotoSansSymbols-Regular.ttf", "seguisym.ttf", "Apple Symbols.ttf", "Arial.ttf"];
const BOLD_FILES: &[&str] = &["Ubuntu-B.ttf", "NotoSans-Bold.ttf", "DejaVuSans-Bold.ttf", "segoeuib.ttf", "Arial Bold.ttf", "Cantarell-Bold.otf"];

fn font_dirs() -> Vec<PathBuf> {
    let mut d: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        let win = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        d.push(win.join("Fonts"));
    } else if cfg!(target_os = "macos") {
        d.extend(["/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts"].map(PathBuf::from));
    } else {
        d.extend(["/usr/share/fonts", "/usr/local/share/fonts", "/run/host/fonts", "/run/host/user-fonts"].map(PathBuf::from));
        if let Some(h) = std::env::var_os("HOME") {
            d.push(PathBuf::from(h).join(".local/share/fonts"));
        }
    }
    d
}

fn find(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    fn walk(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
        let rd = std::fs::read_dir(dir).ok()?;
        let mut subdirs = vec![];
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                subdirs.push(p);
            } else if p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)) {
                return Some(p);
            }
        }
        if depth == 0 {
            return None;
        }
        subdirs.iter().find_map(|s| walk(s, name, depth - 1))
    }
    dirs.iter().find_map(|d| walk(d, name, 4))
}

fn load(path: &Path) -> Option<Arc<FontData>> {
    let bytes = std::fs::read(path).ok()?;
    // Very large files (full-Unicode fonts) cost too much memory as a fallback.
    (bytes.len() < 12 * 1024 * 1024).then(|| Arc::new(FontData::from_owned(bytes)))
}

pub fn install(ctx: &egui::Context) {
    let dirs = font_dirs();
    let mut defs = FontDefinitions::default();
    let mut added = 0;
    for f in SYMBOL_FILES {
        if added == 2 {
            break;
        }
        if let Some(data) = find(&dirs, f).and_then(|p| load(&p)) {
            let key = format!("fallback-{added}");
            defs.font_data.insert(key.clone(), data);
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                defs.families.entry(fam).or_default().push(key.clone());
            }
            added += 1;
        }
    }
    let mut bold = false;
    if let Some(data) = BOLD_FILES.iter().find_map(|f| find(&dirs, f)).and_then(|p| load(&p)) {
        defs.font_data.insert("bold-face".into(), data);
        let mut list = vec!["bold-face".to_string()];
        list.extend(defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
        defs.families.insert(FontFamily::Name("bold".into()), list);
        bold = true;
    }
    let _ = BOLD.set(bold);
    ctx.set_fonts(defs);
}
