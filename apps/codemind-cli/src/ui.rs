//! Terminal output helpers.

use anstream::{print, println};
use codemind_app::codemind_models::download::Progress;
use codemind_app::codemind_models::human_size;
use std::io::Write;

pub const RESET: &str = "\x1b[0m";
pub const DIM: &str = "\x1b[2m";
pub const BOLD: &str = "\x1b[1m";
pub const RED: &str = "\x1b[31m";
pub const GREEN: &str = "\x1b[32m";
pub const YELLOW: &str = "\x1b[33m";
pub const CYAN: &str = "\x1b[36m";
pub const MINT: &str = "\x1b[38;5;43m";

pub fn progress(name: &str, p: &Progress) {
    let total = p.total.map(human_size).unwrap_or_else(|| "?".into());
    let speed = if p.bytes_per_sec > 0.0 { format!(" {}/s", human_size(p.bytes_per_sec as u64)) } else { String::new() };
    print!("\r{name}: {} / {total} ({:.0}%){speed}      ", human_size(p.downloaded), p.fraction() * 100.0);
    let _ = std::io::stdout().flush();
}

pub fn diff(d: &str) {
    for l in d.lines().take(80) {
        let c = if l.starts_with("+++") || l.starts_with("---") {
            DIM
        } else if l.starts_with('+') {
            GREEN
        } else if l.starts_with('-') {
            RED
        } else if l.starts_with("@@") {
            CYAN
        } else {
            DIM
        };
        println!("    {c}{l}{RESET}");
    }
    let n = d.lines().count();
    if n > 80 {
        println!("    {DIM}… ({} linhas a mais){RESET}", n - 80);
    }
}
