//! Search tools: glob (file names) and grep (contents), honoring .gitignore.

use crate::{arg_bool, arg_opt_str, arg_str, arg_u64, Tool, ToolContext, ToolOutput};
use async_trait::async_trait;
use codemind_core::permissions::RiskAssessment;
use serde_json::{json, Value};
use std::path::PathBuf;

pub struct Glob;
pub struct Grep;

fn walker(root: &std::path::Path) -> ignore::Walk {
    ignore::WalkBuilder::new(root).hidden(true).git_ignore(true).build()
}

#[async_trait]
impl Tool for Glob {
    fn name(&self) -> &str {
        "glob"
    }
    fn description(&self) -> &str {
        "Encontra arquivos por padrão glob, ex.: `**/*.rs`, `src/**/test_*.py`. Retorna caminhos relativos."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "pattern":{"type":"string"},
            "path":{"type":"string","description":"Diretório base (padrão: raiz)"}
        },"required":["pattern"]})
    }
    fn read_only(&self) -> bool {
        true
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment {
        ctx.path_risk(&ctx.resolve(arg_opt_str(args, "path").unwrap_or(".")), false)
    }
    fn summarize(&self, args: &Value) -> String {
        format!("Buscar arquivos {}", arg_opt_str(args, "pattern").unwrap_or("?"))
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let pattern = arg_str(&args, "pattern")?.to_string();
        let base = ctx.resolve(arg_opt_str(&args, "path").unwrap_or("."));
        let glob = match globset::GlobBuilder::new(&pattern).literal_separator(false).build() {
            Ok(g) => g.compile_matcher(),
            Err(e) => return Ok(ToolOutput::err(format!("padrão inválido: {e}"))),
        };
        let root = ctx.root.clone();
        let res = tokio::task::spawn_blocking(move || {
            let mut hits: Vec<PathBuf> = vec![];
            for e in walker(&base).flatten() {
                if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    continue;
                }
                let rel = e.path().strip_prefix(&base).unwrap_or(e.path());
                if glob.is_match(rel) || glob.is_match(e.file_name()) {
                    hits.push(e.path().strip_prefix(&root).unwrap_or(e.path()).to_path_buf());
                    if hits.len() >= 1000 {
                        break;
                    }
                }
            }
            hits.sort();
            hits
        })
        .await?;
        if res.is_empty() {
            return Ok(ToolOutput::ok("Nenhum arquivo encontrado."));
        }
        Ok(ToolOutput::ok(res.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")))
    }
}

#[async_trait]
impl Tool for Grep {
    fn name(&self) -> &str {
        "grep"
    }
    fn description(&self) -> &str {
        "Pesquisa conteúdo de arquivos com expressão regular. Retorna arquivo:linha:texto. Filtre com `glob` (ex.: `*.rs`)."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "pattern":{"type":"string","description":"Expressão regular"},
            "path":{"type":"string","description":"Diretório ou arquivo (padrão: raiz)"},
            "glob":{"type":"string","description":"Filtro de nomes de arquivo"},
            "ignore_case":{"type":"boolean"},
            "max_results":{"type":"integer","description":"Padrão 200"}
        },"required":["pattern"]})
    }
    fn read_only(&self) -> bool {
        true
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment {
        ctx.path_risk(&ctx.resolve(arg_opt_str(args, "path").unwrap_or(".")), false)
    }
    fn summarize(&self, args: &Value) -> String {
        format!("Pesquisar \"{}\"", arg_opt_str(args, "pattern").unwrap_or("?"))
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let re = match regex::RegexBuilder::new(arg_str(&args, "pattern")?).case_insensitive(arg_bool(&args, "ignore_case")).build() {
            Ok(r) => r,
            Err(e) => return Ok(ToolOutput::err(format!("regex inválida: {e}"))),
        };
        let filter = match arg_opt_str(&args, "glob") {
            Some(g) => Some(globset::Glob::new(g)?.compile_matcher()),
            None => None,
        };
        let base = ctx.resolve(arg_opt_str(&args, "path").unwrap_or("."));
        let max = arg_u64(&args, "max_results").unwrap_or(200) as usize;
        let root = ctx.root.clone();
        let out = tokio::task::spawn_blocking(move || {
            let mut lines = vec![];
            'outer: for e in walker(&base).flatten() {
                if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    continue;
                }
                if let Some(f) = &filter {
                    if !f.is_match(e.file_name()) && !f.is_match(e.path().strip_prefix(&base).unwrap_or(e.path())) {
                        continue;
                    }
                }
                let Ok(bytes) = std::fs::read(e.path()) else { continue };
                if bytes.iter().take(8000).any(|b| *b == 0) {
                    continue;
                }
                let text = String::from_utf8_lossy(&bytes);
                let rel = e.path().strip_prefix(&root).unwrap_or(e.path()).display().to_string();
                for (i, l) in text.lines().enumerate() {
                    if re.is_match(l) {
                        let l = l.trim_end();
                        let l = if l.len() > 300 { &l[..l.char_indices().nth(300).map(|x| x.0).unwrap_or(l.len())] } else { l };
                        lines.push(format!("{rel}:{}:{l}", i + 1));
                        if lines.len() >= max {
                            lines.push(format!("… (limite de {max} resultados)"));
                            break 'outer;
                        }
                    }
                }
            }
            lines
        })
        .await?;
        if out.is_empty() {
            return Ok(ToolOutput::ok("Nenhuma ocorrência."));
        }
        Ok(ToolOutput::ok(out.join("\n")))
    }
}
