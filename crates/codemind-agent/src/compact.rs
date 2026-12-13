//! Context-window management: estimate tokens and summarize old messages.

use codemind_llm::{ChatRequest, Message, Provider, Role};

/// Rough token estimate (≈4 characters per token, plus overhead).
pub fn estimate_tokens(msgs: &[Message]) -> usize {
    msgs.iter()
        .map(|m| (m.content.len() + m.tool_calls.iter().map(|c| c.arguments.to_string().len() + c.name.len()).sum::<usize>()) / 4 + 6)
        .sum()
}

/// Index where the kept tail starts: a user message (not a tool result) such
/// that the tail fits in `tail_budget` tokens. Returns 0 when nothing can be cut.
pub fn cut_point(msgs: &[Message], tail_budget: usize) -> usize {
    let mut best = 0;
    for i in (1..msgs.len()).rev() {
        if msgs[i].role == Role::User {
            if estimate_tokens(&msgs[i..]) > tail_budget && best != 0 {
                break;
            }
            best = i;
        }
    }
    best
}

fn transcript(msgs: &[Message]) -> String {
    let mut t = String::new();
    for m in msgs {
        let who = match m.role {
            Role::User => "Usuário",
            Role::Assistant => "Assistente",
            Role::Tool => "Resultado de ferramenta",
            Role::System => "Sistema",
        };
        let c: String = m.content.chars().take(2000).collect();
        t.push_str(&format!("## {who}\n{c}\n"));
        for call in &m.tool_calls {
            let a: String = call.arguments.to_string().chars().take(500).collect();
            t.push_str(&format!("(chamou {} {a})\n", call.name));
        }
    }
    t
}

/// Summarize `msgs` with the provider. Falls back to a mechanical summary.
pub async fn summarize(provider: &dyn Provider, model: &str, msgs: &[Message]) -> String {
    let req = ChatRequest {
        model: model.to_string(),
        messages: vec![
            Message::system("Você resume conversas de um agente de programação para que o trabalho possa continuar. Seja factual e conciso."),
            Message::user(format!(
                "Resuma a conversa abaixo preservando: objetivo do usuário, decisões tomadas, arquivos lidos e alterados, comandos executados e seus resultados, erros pendentes e próximos passos.\n\n{}",
                transcript(msgs)
            )),
        ],
        max_tokens: Some(1500),
        temperature: Some(0.1),
        ..Default::default()
    };
    match provider.complete(req).await {
        Ok(r) if !r.text.trim().is_empty() => r.text,
        _ => {
            let users: Vec<String> = msgs.iter().filter(|m| m.role == Role::User).map(|m| m.content.chars().take(300).collect()).collect();
            format!("(resumo automático indisponível) Pedidos anteriores do usuário:\n- {}", users.join("\n- "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cut_keeps_last_user_turn() {
        let mut m = vec![];
        for i in 0..10 {
            m.push(Message::user(format!("pedido {i} {}", "x".repeat(400))));
            m.push(Message::assistant("y".repeat(400)));
        }
        let c = cut_point(&m, 300);
        assert_eq!(c, 18);
        assert_eq!(m[c].role, Role::User);
        assert_eq!(cut_point(&m[..1], 300), 0);
    }
}
