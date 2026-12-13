//! System prompt, project context and the prompt-based tool protocol used by
//! models without native tool calling.

use codemind_llm::{new_call_id, Message, Role, ToolCall, ToolSpec};
use serde_json::Value;
use std::path::Path;

/// Files read from the project root as persistent instructions.
pub const CONTEXT_FILES: &[&str] = &["CODEMIND.md", "AGENTS.md", "CLAUDE.md", ".codemind/instructions.md"];

pub fn base_prompt() -> &'static str {
    r#"Você é o CodeMind, um agente de programação que trabalha diretamente no projeto do usuário usando ferramentas.

Como trabalhar:
1. Entenda antes de agir: explore a estrutura (list_dir, glob, grep) e leia os arquivos relevantes.
2. Planeje: para tarefas com 3 ou mais etapas, crie um plano com todo_write e mantenha-o atualizado.
3. Execute em passos pequenos. Prefira edit_file a reescrever arquivos inteiros. Leia um arquivo antes de editá-lo.
4. Verifique: depois de alterar código, compile e rode os testes relevantes com run_command. Uma tarefa só está concluída quando foi verificada.
5. Corrija: se a verificação falhar, analise o erro, corrija e verifique de novo.
6. Responda de forma curta e objetiva, dizendo o que foi feito e o que foi verificado. Se algo não pôde ser verificado, diga claramente.

Regras:
- Trabalhe dentro do diretório do projeto. Não altere arquivos fora dele sem necessidade.
- Não invente resultados de comandos ou testes.
- Não faça commits, push, instalações ou exclusões sem que o usuário tenha pedido.
- Não exponha segredos (arquivos .env, chaves) nas respostas.
- Use a ferramenta `task` para delegar investigações amplas e independentes a subagentes."#
}

/// Load persistent instruction files and a short project overview.
pub fn project_context(root: &Path) -> String {
    let mut out = format!(
        "\n\n# Projeto\nDiretório raiz: {}\nSistema: {} ({}); shell de run_command: {}\n",
        root.display(),
        std::env::consts::OS,
        std::env::consts::ARCH,
        codemind_core::platform::shell_name()
    );
    out.push_str(&format!("Data: {}\n", chrono::Local::now().format("%Y-%m-%d")));
    if root.join(".git").exists() {
        out.push_str("Repositório git: sim\n");
    }
    for f in CONTEXT_FILES {
        let p = root.join(f);
        if let Ok(t) = std::fs::read_to_string(&p) {
            let t: String = t.chars().take(20_000).collect();
            out.push_str(&format!("\n# Instruções do projeto ({f})\n{t}\n"));
        }
    }
    if let Ok(tree) = codemind_tools::fs_tools::tree(root, 2, 150) {
        out.push_str(&format!("\n# Estrutura (resumida)\n{tree}"));
    }
    out
}

/// Tool instructions for the prompt-based protocol.
pub fn prompted_tools_section(tools: &[ToolSpec]) -> String {
    let mut s = String::from(
        "\n\n# Ferramentas\nVocê pode chamar ferramentas. Para chamar uma, escreva EXATAMENTE neste formato (JSON válido em uma linha):\n<tool_call>{\"name\": \"NOME\", \"arguments\": {...}}</tool_call>\nVocê pode fazer várias chamadas na mesma resposta. Depois de chamar ferramentas, PARE e aguarde os resultados, que chegarão em <tool_result>. Quando terminar a tarefa, responda sem chamadas de ferramenta.\n\nFerramentas disponíveis:\n",
    );
    for t in tools {
        s.push_str(&format!("\n## {}\n{}\nParâmetros (JSON Schema): {}\n", t.name, t.description, t.parameters));
    }
    s
}

/// Extract `<tool_call>` blocks (also tolerates ```tool_call fences). Returns
/// the text without the calls and the parsed calls.
pub fn parse_prompted_calls(text: &str) -> (String, Vec<ToolCall>) {
    let mut calls = vec![];
    let mut clean = String::new();
    let mut rest = text;
    loop {
        let open = rest.find("<tool_call>");
        let Some(i) = open else {
            clean.push_str(rest);
            break;
        };
        clean.push_str(&rest[..i]);
        let after = &rest[i + "<tool_call>".len()..];
        let (body, next) = match after.find("</tool_call>") {
            Some(j) => (&after[..j], &after[j + "</tool_call>".len()..]),
            None => (after, ""),
        };
        if let Some(c) = parse_call_json(body) {
            calls.push(c);
        }
        rest = next;
    }
    (clean.trim().to_string(), calls)
}

fn parse_call_json(body: &str) -> Option<ToolCall> {
    let b = body.trim().trim_start_matches("```json").trim_start_matches("```").trim_end_matches("```").trim();
    let v: Value = serde_json::from_str(b).ok()?;
    let name = v.get("name")?.as_str()?.to_string();
    let mut args = v.get("arguments").or_else(|| v.get("parameters")).cloned().unwrap_or(Value::Object(Default::default()));
    if let Value::String(s) = &args {
        args = serde_json::from_str(s).unwrap_or(args);
    }
    Some(ToolCall { id: new_call_id(), name, arguments: args })
}

/// Convert native tool messages into plain text for the prompted protocol.
pub fn to_prompted_messages(msgs: &[Message]) -> Vec<Message> {
    let mut out: Vec<Message> = vec![];
    for m in msgs {
        match m.role {
            Role::Assistant if !m.tool_calls.is_empty() => {
                let mut t = m.content.clone();
                for c in &m.tool_calls {
                    t.push_str(&format!("\n<tool_call>{}</tool_call>", serde_json::json!({"name": c.name, "arguments": c.arguments})));
                }
                out.push(Message::assistant(t.trim().to_string()));
            }
            Role::Tool => {
                let block = format!(
                    "<tool_result name=\"{}\"{}>\n{}\n</tool_result>",
                    m.name.clone().unwrap_or_default(),
                    if m.is_error { " error=\"true\"" } else { "" },
                    m.content
                );
                // Merge consecutive results into one user message.
                if let Some(last) = out.last_mut() {
                    if last.role == Role::User && last.content.starts_with("<tool_result") {
                        last.content.push('\n');
                        last.content.push_str(&block);
                        continue;
                    }
                }
                out.push(Message::user(block));
            }
            _ => out.push(m.clone()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_calls() {
        let t = "Vou ler.\n<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a\"}}</tool_call>\n<tool_call>```json\n{\"name\":\"grep\",\"arguments\":\"{\\\"pattern\\\":\\\"x\\\"}\"}\n```</tool_call>";
        let (clean, calls) = parse_prompted_calls(t);
        assert_eq!(clean, "Vou ler.");
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].arguments["path"], "a");
        assert_eq!(calls[1].arguments["pattern"], "x");
    }

    #[test]
    fn converts_messages() {
        let c = ToolCall { id: "1".into(), name: "f".into(), arguments: serde_json::json!({}) };
        let m = to_prompted_messages(&[
            Message::assistant_with_tools("x", vec![c.clone()]),
            Message::tool_result(&c, "r1", false),
            Message::tool_result(&c, "r2", true),
        ]);
        assert_eq!(m.len(), 2);
        assert!(m[0].content.contains("<tool_call>"));
        assert!(m[1].content.contains("r1") && m[1].content.contains("error=\"true\""));
    }
}
