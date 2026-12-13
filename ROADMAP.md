# Roadmap — CodeMind

Agente de programação open source, local-first, em Rust.

## Fase 0 — Fundação
- [x] Workspace Cargo modular
- [x] `codemind-core`: caminhos, configuração, permissões, segredos, plataforma
- [x] Arquivos de acompanhamento e documentação inicial

## Fase 1 — Inferência
- [x] `codemind-llm`: tipos de mensagem, streaming, tool calling
- [x] Provedor OpenAI-compatível (llama-server, Ollama, OpenAI, DeepSeek, OpenRouter)
- [x] Provedor Anthropic
- [x] Provedor Gemini
- [x] Protocolo de ferramentas por prompt (modelos sem tool calling nativo)

## Fase 2 — Ferramentas e agente
- [x] `codemind-tools`: ler, escrever, editar, excluir, listar, glob, grep, shell, git, tarefas
- [x] Checkpoints de arquivos (desfazer alterações)
- [x] `codemind-agent`: loop planejar → executar → verificar → corrigir
- [x] Sessões persistentes e retomada
- [x] Contexto de projeto (CODEMIND.md / AGENTS.md / CLAUDE.md)
- [x] Compactação de contexto
- [x] Subagentes e execução paralela segura
- [x] Hooks

## Fase 3 — Modelos locais
- [x] Detecção de hardware (CPU, RAM, GPU/VRAM)
- [x] Leitor de cabeçalho GGUF
- [x] Catálogo + busca Hugging Face
- [x] Download retomável com progresso e SHA-256
- [x] Recomendação de quantização/contexto conforme hardware
- [x] Runtime llama.cpp (`llama-server`) baixado sob demanda
- [x] Backend Ollama opcional

## Fase 4 — Extensões
- [x] Skills (formato SKILL.md compatível), verificação de segurança
- [x] Cliente MCP (stdio)
- [x] Comandos personalizados

## Fase 5 — Interfaces
- [x] CLI (`codemind`)
- [x] GUI (egui): chat, arquivos, código, diff, terminal, tarefas, modelos, skills, configurações, monitor, temas

## Fase 6 — Distribuição
- [x] Atualizador com verificação SHA-256 + assinatura Ed25519
- [~] Flatpak (+ manifesto Flathub), AppImage — arquivos prontos e validados (desktop/AppStream); build real pendente no CI
- [~] Instalador Windows (MSI via WiX) + ZIP — `.exe` compilados por cross-build; MSI pendente no CI
- [~] macOS DMG/PKG (universal), assinatura/notarização — script pronto; build pendente no CI (precisa de macOS)
- [x] CI multiplataforma (fmt, clippy, testes em Linux/Windows/macOS, validação de arquivos de pacote) — passando
- [~] Workflow de release (pacotes + release em rascunho) — escrito; roda ao enviar uma tag `v*`

Legenda: `[x]` implementado e validado; `[~]` implementado, validação pendente.

## Fase 7 — Próximos passos
- [ ] Primeira execução do workflow de release (tag `v0.1.0`) e correções
- [ ] Teste real com modelos GGUF e runtime llama.cpp (rede de desenvolvimento bloqueia downloads)
- [ ] Terminal com PTY (hoje é por linhas)
- [ ] Opção de chaveiro do sistema (Secret Service / Keychain / Credential Manager)
- [ ] Traduções da interface (hoje em português)
- [ ] Envio ao Flathub
