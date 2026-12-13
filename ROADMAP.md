# Roadmap — CodeMind

Agente de programação open source, local-first, em Rust.

## Fase 0 — Fundação
- [x] Workspace Cargo modular
- [x] `codemind-core`: caminhos, configuração, permissões, segredos, plataforma
- [x] Arquivos de acompanhamento e documentação inicial

## Fase 1 — Inferência
- [ ] `codemind-llm`: tipos de mensagem, streaming, tool calling
- [ ] Provedor OpenAI-compatível (llama-server, Ollama, OpenAI, DeepSeek, OpenRouter)
- [ ] Provedor Anthropic
- [ ] Provedor Gemini
- [ ] Protocolo de ferramentas por prompt (modelos sem tool calling nativo)

## Fase 2 — Ferramentas e agente
- [ ] `codemind-tools`: ler, escrever, editar, excluir, listar, glob, grep, shell, git, tarefas
- [ ] Checkpoints de arquivos (desfazer alterações)
- [ ] `codemind-agent`: loop planejar → executar → verificar → corrigir
- [ ] Sessões persistentes e retomada
- [ ] Contexto de projeto (CODEMIND.md / AGENTS.md / CLAUDE.md)
- [ ] Compactação de contexto
- [ ] Subagentes e execução paralela segura
- [ ] Hooks

## Fase 3 — Modelos locais
- [ ] Detecção de hardware (CPU, RAM, GPU/VRAM)
- [ ] Leitor de cabeçalho GGUF
- [ ] Catálogo + busca Hugging Face
- [ ] Download retomável com progresso e SHA-256
- [ ] Recomendação de quantização/contexto conforme hardware
- [ ] Runtime llama.cpp (`llama-server`) baixado sob demanda
- [ ] Backend Ollama opcional

## Fase 4 — Extensões
- [ ] Skills (formato SKILL.md compatível), verificação de segurança
- [ ] Cliente MCP (stdio)
- [ ] Comandos personalizados

## Fase 5 — Interfaces
- [ ] CLI (`codemind`)
- [ ] GUI (egui): chat, arquivos, código, diff, terminal, tarefas, modelos, skills, configurações, monitor, temas

## Fase 6 — Distribuição
- [ ] Atualizador com verificação SHA-256 + assinatura Ed25519
- [ ] Flatpak (+ manifesto Flathub), AppImage
- [ ] Instalador Windows (MSI via WiX / NSIS)
- [ ] macOS DMG (universal), assinatura/notarização em CI
- [ ] CI de build multiplataforma
