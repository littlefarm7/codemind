//! SKILL.md parsing (YAML frontmatter subset + markdown body).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillManifest {
    pub name: String,
    pub description: String,
    pub license: Option<String>,
    pub allowed_tools: Vec<String>,
    pub category: Option<String>,
    pub version: Option<String>,
    pub body: String,
    pub extra: BTreeMap<String, String>,
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) {
        s[1..s.len() - 1].to_string()
    } else {
        s.to_string()
    }
}

fn list(s: &str) -> Vec<String> {
    let s = s.trim().trim_start_matches('[').trim_end_matches(']');
    s.split([',', ' ']).map(unquote).filter(|x| !x.is_empty()).collect()
}

impl SkillManifest {
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let text = text.trim_start_matches('\u{feff}');
        let rest = text.strip_prefix("---").ok_or_else(|| anyhow::anyhow!("SKILL.md sem frontmatter (---)"))?;
        let end = rest.find("\n---").ok_or_else(|| anyhow::anyhow!("frontmatter não fechado"))?;
        let fm = &rest[..end];
        let body = rest[end + 4..].trim_start_matches(['-', '\r', '\n']).to_string();
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        let mut parent: Option<String> = None;
        let mut last_key: Option<String> = None;
        for line in fm.lines() {
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            let indented = line.starts_with(' ') || line.starts_with('\t');
            let t = line.trim();
            if indented && t.starts_with("- ") {
                if let Some(k) = &last_key {
                    let e = map.entry(k.clone()).or_default();
                    if !e.is_empty() {
                        e.push(',');
                    }
                    e.push_str(&unquote(&t[2..]));
                }
                continue;
            }
            let Some((k, v)) = t.split_once(':') else { continue };
            let key =
                if indented { parent.as_ref().map(|p| format!("{p}.{}", k.trim())).unwrap_or_else(|| k.trim().to_string()) } else { k.trim().to_string() };
            if !indented {
                parent = if v.trim().is_empty() { Some(k.trim().to_string()) } else { None };
            }
            last_key = Some(key.clone());
            map.insert(key, unquote(v));
        }
        let name = map.remove("name").filter(|n| !n.is_empty()).ok_or_else(|| anyhow::anyhow!("frontmatter sem `name`"))?;
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') || name.starts_with('.') {
            anyhow::bail!("nome de skill inválido: {name} (use letras, números e hífens)");
        }
        let description = map.remove("description").unwrap_or_default();
        Ok(Self {
            name,
            description,
            license: map.remove("license"),
            allowed_tools: map.remove("allowed-tools").map(|s| list(&s)).unwrap_or_default(),
            category: map.remove("metadata.category").or_else(|| map.remove("category")),
            version: map.remove("metadata.version").or_else(|| map.remove("version")),
            body,
            extra: map,
        })
    }

    pub fn load(dir: &Path) -> anyhow::Result<Self> {
        Self::parse(&std::fs::read_to_string(dir.join("SKILL.md"))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_frontmatter() {
        let m = SkillManifest::parse("---\nname: pdf-tools\ndescription: \"Edita PDFs: mescla e divide\"\nlicense: MIT\nallowed-tools: [read_file, run_command]\nmetadata:\n  category: Documentos\n  version: \"2.1\"\n---\n# Corpo\ntexto").unwrap();
        assert_eq!(m.name, "pdf-tools");
        assert_eq!(m.description, "Edita PDFs: mescla e divide");
        assert_eq!(m.allowed_tools, vec!["read_file", "run_command"]);
        assert_eq!(m.category.as_deref(), Some("Documentos"));
        assert_eq!(m.version.as_deref(), Some("2.1"));
        assert!(m.body.starts_with("# Corpo"));
        let l = SkillManifest::parse("---\nname: x\nallowed-tools:\n  - a\n  - b\n---\n").unwrap();
        assert_eq!(l.allowed_tools, vec!["a", "b"]);
        assert!(SkillManifest::parse("no frontmatter").is_err());
        assert!(SkillManifest::parse("---\nname: ../evil\n---\n").is_err());
    }
}
