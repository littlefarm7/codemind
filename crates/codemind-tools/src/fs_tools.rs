//! File tools: read, write, edit, delete, list.

use crate::{arg_bool, arg_opt_str, arg_str, arg_u64, diff, Tool, ToolContext, ToolOutput};
use async_trait::async_trait;
use codemind_core::permissions::{Risk, RiskAssessment};
use serde_json::{json, Value};

pub struct ReadFile;
pub struct WriteFile;
pub struct EditFile;
pub struct DeleteFile;
pub struct ListDir;

#[async_trait]
impl Tool for ReadFile {
    fn name(&self) -> &str {
        "read_file"
    }
    fn description(&self) -> &str {
        "Lê um arquivo de texto e retorna o conteúdo com números de linha. Use offset/limit para arquivos grandes."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "path":{"type":"string","description":"Caminho relativo à raiz do projeto ou absoluto"},
            "offset":{"type":"integer","description":"Primeira linha (1 = início)"},
            "limit":{"type":"integer","description":"Número máximo de linhas (padrão 2000)"}
        },"required":["path"]})
    }
    fn read_only(&self) -> bool {
        true
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment {
        ctx.path_risk(&ctx.resolve(arg_opt_str(args, "path").unwrap_or("")), false)
    }
    fn summarize(&self, args: &Value) -> String {
        format!("Ler {}", arg_opt_str(args, "path").unwrap_or("?"))
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let path = ctx.resolve(arg_str(&args, "path")?);
        let bytes = match tokio::fs::read(&path).await {
            Ok(b) => b,
            Err(e) => return Ok(ToolOutput::err(format!("não foi possível ler {}: {e}", ctx.display(&path)))),
        };
        if bytes.iter().take(8000).any(|b| *b == 0) {
            return Ok(ToolOutput::err(format!("{} parece ser um arquivo binário ({} bytes)", ctx.display(&path), bytes.len())));
        }
        let text = String::from_utf8_lossy(&bytes);
        let offset = arg_u64(&args, "offset").unwrap_or(1).max(1) as usize;
        let limit = arg_u64(&args, "limit").unwrap_or(2000) as usize;
        let total = text.lines().count();
        let mut out = String::new();
        for (i, line) in text.lines().enumerate().skip(offset - 1).take(limit) {
            let line = if line.len() > 2000 { &line[..line.char_indices().nth(2000).map(|x| x.0).unwrap_or(line.len())] } else { line };
            out.push_str(&format!("{:>6}\t{}\n", i + 1, line));
        }
        if total == 0 {
            out.push_str("(arquivo vazio)");
        } else if offset - 1 + limit < total {
            out.push_str(&format!("… ({} linhas no total; use offset para continuar)", total));
        }
        Ok(ToolOutput::ok(out))
    }
}

#[async_trait]
impl Tool for WriteFile {
    fn name(&self) -> &str {
        "write_file"
    }
    fn description(&self) -> &str {
        "Cria ou substitui um arquivo com o conteúdo informado. Cria diretórios intermediários. Prefira edit_file para mudanças pequenas."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "path":{"type":"string"},
            "content":{"type":"string","description":"Conteúdo completo do arquivo"}
        },"required":["path","content"]})
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment {
        let p = ctx.resolve(arg_opt_str(args, "path").unwrap_or(""));
        let mut a = ctx.path_risk(&p, true);
        if p.exists() {
            a.reasons.push("substitui arquivo existente".into());
        }
        a
    }
    fn summarize(&self, args: &Value) -> String {
        format!("Escrever {}", arg_opt_str(args, "path").unwrap_or("?"))
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let path = ctx.resolve(arg_str(&args, "path")?);
        let content = arg_str(&args, "content")?;
        let old = tokio::fs::read_to_string(&path).await.unwrap_or_default();
        ctx.checkpoints.record(&ctx.checkpoint_id, &path);
        if let Some(p) = path.parent() {
            tokio::fs::create_dir_all(p).await?;
        }
        tokio::fs::write(&path, content).await?;
        let rel = ctx.display(&path);
        let (a, d) = diff::stats(&old, content);
        Ok(ToolOutput::ok(format!("Arquivo {rel} escrito ({} linhas, +{a} -{d}).", content.lines().count()))
            .with_diff(diff::unified(&rel, &old, content)))
    }
}

#[async_trait]
impl Tool for EditFile {
    fn name(&self) -> &str {
        "edit_file"
    }
    fn description(&self) -> &str {
        "Substitui um trecho exato de um arquivo. `old_string` deve aparecer exatamente uma vez (inclua contexto suficiente), a menos que replace_all seja true. Leia o arquivo antes de editar."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "path":{"type":"string"},
            "old_string":{"type":"string","description":"Texto exato a substituir"},
            "new_string":{"type":"string","description":"Novo texto"},
            "replace_all":{"type":"boolean","description":"Substituir todas as ocorrências"}
        },"required":["path","old_string","new_string"]})
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment {
        ctx.path_risk(&ctx.resolve(arg_opt_str(args, "path").unwrap_or("")), true)
    }
    fn summarize(&self, args: &Value) -> String {
        format!("Editar {}", arg_opt_str(args, "path").unwrap_or("?"))
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let path = ctx.resolve(arg_str(&args, "path")?);
        let old_s = arg_str(&args, "old_string")?;
        let new_s = arg_str(&args, "new_string")?;
        let all = arg_bool(&args, "replace_all");
        let rel = ctx.display(&path);
        let text = match tokio::fs::read_to_string(&path).await {
            Ok(t) => t,
            Err(e) => return Ok(ToolOutput::err(format!("não foi possível ler {rel}: {e}"))),
        };
        if old_s.is_empty() {
            return Ok(ToolOutput::err("old_string não pode ser vazio; use write_file para criar arquivos"));
        }
        if old_s == new_s {
            return Ok(ToolOutput::err("old_string e new_string são iguais"));
        }
        let count = text.matches(old_s).count();
        // Tolerate CRLF files when the model sends LF.
        let (text_norm, crlf) = if count == 0 && text.contains("\r\n") { (text.replace("\r\n", "\n"), true) } else { (text.clone(), false) };
        let count = if crlf { text_norm.matches(old_s).count() } else { count };
        if count == 0 {
            return Ok(ToolOutput::err(format!(
                "old_string não encontrado em {rel}. Leia o arquivo novamente e copie o trecho exato (incluindo espaços e indentação)."
            )));
        }
        if count > 1 && !all {
            return Ok(ToolOutput::err(format!(
                "old_string aparece {count} vezes em {rel}. Inclua mais contexto para torná-lo único ou use replace_all."
            )));
        }
        let mut new_text = if all { text_norm.replace(old_s, new_s) } else { text_norm.replacen(old_s, new_s, 1) };
        if crlf {
            new_text = new_text.replace('\n', "\r\n");
        }
        ctx.checkpoints.record(&ctx.checkpoint_id, &path);
        tokio::fs::write(&path, &new_text).await?;
        let (a, d) = diff::stats(&text, &new_text);
        Ok(ToolOutput::ok(format!("{rel} editado ({count} substituição(ões), +{a} -{d}).")).with_diff(diff::unified(&rel, &text, &new_text)))
    }
}

#[async_trait]
impl Tool for DeleteFile {
    fn name(&self) -> &str {
        "delete_file"
    }
    fn description(&self) -> &str {
        "Exclui um arquivo (não diretórios). Sempre requer confirmação do usuário. O conteúdo fica salvo no checkpoint."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]})
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment {
        let p = ctx.resolve(arg_opt_str(args, "path").unwrap_or(""));
        let mut a = ctx.path_risk(&p, true);
        a.raise(Risk::High, "exclui arquivo");
        a
    }
    fn summarize(&self, args: &Value) -> String {
        format!("Excluir {}", arg_opt_str(args, "path").unwrap_or("?"))
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let path = ctx.resolve(arg_str(&args, "path")?);
        let rel = ctx.display(&path);
        if path.is_dir() {
            return Ok(ToolOutput::err(format!("{rel} é um diretório; exclusão de diretórios não é permitida por esta ferramenta")));
        }
        if !path.exists() {
            return Ok(ToolOutput::err(format!("{rel} não existe")));
        }
        let old = tokio::fs::read_to_string(&path).await.unwrap_or_default();
        ctx.checkpoints.record(&ctx.checkpoint_id, &path);
        tokio::fs::remove_file(&path).await?;
        Ok(ToolOutput::ok(format!("{rel} excluído (recuperável pelo checkpoint).")).with_diff(diff::unified(&rel, &old, "")))
    }
}

#[async_trait]
impl Tool for ListDir {
    fn name(&self) -> &str {
        "list_dir"
    }
    fn description(&self) -> &str {
        "Lista arquivos e diretórios em forma de árvore (respeita .gitignore). Use depth para controlar a profundidade."
    }
    fn parameters(&self) -> Value {
        json!({"type":"object","properties":{
            "path":{"type":"string","description":"Diretório (padrão: raiz do projeto)"},
            "depth":{"type":"integer","description":"Profundidade máxima (padrão 2)"}
        }})
    }
    fn read_only(&self) -> bool {
        true
    }
    fn assess(&self, ctx: &ToolContext, args: &Value) -> RiskAssessment {
        ctx.path_risk(&ctx.resolve(arg_opt_str(args, "path").unwrap_or(".")), false)
    }
    fn summarize(&self, args: &Value) -> String {
        format!("Listar {}", arg_opt_str(args, "path").unwrap_or("."))
    }
    async fn run(&self, ctx: &ToolContext, args: Value) -> anyhow::Result<ToolOutput> {
        let dir = ctx.resolve(arg_opt_str(&args, "path").unwrap_or("."));
        let depth = arg_u64(&args, "depth").unwrap_or(2) as usize;
        let out = tokio::task::spawn_blocking(move || tree(&dir, depth, 500)).await??;
        Ok(ToolOutput::ok(out))
    }
}

/// Text tree of a directory respecting ignore files.
pub fn tree(dir: &std::path::Path, depth: usize, max_entries: usize) -> anyhow::Result<String> {
    if !dir.is_dir() {
        anyhow::bail!("{} não é um diretório", dir.display());
    }
    let mut out = format!("{}/\n", dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| dir.display().to_string()));
    let walker = ignore::WalkBuilder::new(dir).max_depth(Some(depth)).hidden(true).sort_by_file_name(|a, b| a.cmp(b)).build();
    let mut n = 0;
    for e in walker.flatten() {
        if e.depth() == 0 {
            continue;
        }
        n += 1;
        if n > max_entries {
            out.push_str(&format!("… (mais de {max_entries} entradas)\n"));
            break;
        }
        let name = e.file_name().to_string_lossy();
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        out.push_str(&format!("{}{}{}\n", "  ".repeat(e.depth()), name, if is_dir { "/" } else { "" }));
    }
    Ok(out)
}
