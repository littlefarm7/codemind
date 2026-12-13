# Tarefas

## Em andamento
- Nenhuma. Fases 0–5 concluídas; Fase 6 aguardando a primeira execução do CI.

## Próxima tarefa
Rodar os workflows de CI/release no GitHub (exige enviar uma tag, o que publica
uma release em rascunho — requer autorização do mantenedor) e corrigir o que falhar.

## Pendentes
Veja `ROADMAP.md` (Fase 6 itens `[~]` e Fase 7).

## Concluídas
- [x] Workspace e `codemind-core` (8 testes)
- [x] `codemind-llm` (5 testes, servidor SSE simulado)
- [x] `codemind-tools` (6 testes)
- [x] `codemind-agent` (12 testes: edição/verificação, permissão negada, somente leitura,
      protocolo por prompt, subagentes paralelos, sessões, cancelamento)
- [x] `codemind-models` (15 testes, incluindo llama-server simulado)
- [x] `codemind-skills` (4), `codemind-mcp` (1, servidor MCP stdio em Python), `codemind-updater` (5)
- [x] `codemind-app` (3) e CLI (teste ponta a ponta com servidor OpenAI simulado)
- [x] GUI: testada em tela virtual (Xvfb) — chat com plano, diff, permissões e comando;
      terminal; projetos; tarefas/checkpoints/histórico; modelos; configurações; temas
- [x] Empacotamento: arquivos Linux validados (`desktop-file-validate`, `appstreamcli`),
      `.exe` do Windows compilados (cross-build), manifesto de atualização assinado e verificado
- [x] `cargo fmt`, `cargo clippy` sem avisos; 59 testes passando

## Limitações conhecidas do ambiente de desenvolvimento
- A rede não acessa `huggingface.co` nem downloads de releases do GitHub: download real de
  modelos e instalação real do runtime não foram testados aqui (testados com servidores simulados).
- Sem GPU: aceleração CUDA/Vulkan/Metal não testada.
- macOS não disponível: build e assinatura só no CI.
