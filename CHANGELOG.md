# Changelog

Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/).
Versões seguem [SemVer](https://semver.org/lang/pt-BR/).

## [Unreleased]
### Fixed
- O `appimagetool` não é mais publicado junto com os pacotes da release.

## [0.1.0] - 2026-12-13
### Added
- Fontes do sistema como reserva para ícones e negrito; rolagem automática do chat; cartões de plano recolhidos.
- Árvore de arquivos e buscas ignoram pastas de cache (`__pycache__`, `node_modules`, `.venv`…).
- Mensagens de risco e de erro em português; skills de exemplo em `examples/skills`.
- `codemind-core`: caminhos por plataforma, configurações TOML, política de permissões
  com classificação de risco, credenciais cifradas, abstrações de sistema operacional,
  criação de processos sem janela de console no Windows, comandos no hospedeiro dentro do Flatpak.
- `codemind-llm`: provedores OpenAI-compatível (llama.cpp, Ollama, OpenAI, DeepSeek,
  OpenRouter), Anthropic e Gemini com streaming e chamada de ferramentas; protocolo de
  ferramentas por prompt para modelos sem suporte nativo.
- `codemind-tools`: ler, escrever, editar, excluir, listar, glob, grep, shell, git e plano
  de tarefas; checkpoints para desfazer alterações.
- `codemind-agent`: ciclo planejar → executar → verificar → corrigir, permissões, sessões
  persistentes e retomada, contexto do projeto, compactação, subagentes paralelos, hooks.
- `codemind-models`: detecção de hardware, leitor GGUF, catálogo e recomendação,
  busca/download no Hugging Face com retomada e SHA-256, runtime `llama-server` sob demanda,
  backend Ollama.
- `codemind-skills` (SKILL.md, análise de segurança) e `codemind-mcp` (stdio e HTTP).
- `codemind-updater`: manifesto assinado (Ed25519) + SHA-256.
- CLI `codemind` e interface gráfica `codemind-gui` (egui).
- Empacotamento: Flatpak, AppImage, MSI/ZIP (Windows), DMG/PKG (macOS), workflows de CI e release.
