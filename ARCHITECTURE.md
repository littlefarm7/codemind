# Arquitetura

CodeMind é um workspace Cargo com crates pequenos e independentes. As interfaces
(CLI e GUI) usam apenas `codemind-app`, que monta os demais.

```
apps/codemind-gui ─┐
apps/codemind-cli ─┴─> codemind-app ─┬─> codemind-agent ─┬─> codemind-tools ─┐
                                     │                   └─> codemind-llm ───┤
                                     ├─> codemind-models                     ├─> codemind-core
                                     ├─> codemind-skills ──> codemind-tools  │
                                     ├─> codemind-mcp ─────> codemind-tools  │
                                     └─> (codemind-updater usado pelas apps) ┘
```

| Crate | Responsabilidade |
|---|---|
| `codemind-core` | Caminhos por plataforma, `Settings` (TOML), política de permissões e classificação de risco, segredos cifrados, abstrações de SO (shell, executáveis, Flatpak). |
| `codemind-llm` | Trait `Provider` com streaming e tool calling. Implementações: OpenAI-compatível (llama-server, Ollama, OpenAI, DeepSeek, OpenRouter…), Anthropic, Gemini. Decodificador SSE próprio. |
| `codemind-tools` | Trait `Tool` (schema, avaliação de risco, execução). Ferramentas: `read_file`, `write_file`, `edit_file`, `delete_file`, `list_dir`, `glob`, `grep`, `run_command`, `git`, `todo_write`. Checkpoints de arquivos e diffs. |
| `codemind-agent` | Loop do agente, permissões, hooks, subagentes (`task`), sessões persistentes, compactação de contexto, protocolo de ferramentas por prompt. |
| `codemind-models` | Detecção de hardware, leitor GGUF, catálogo, recomendação (contexto/GPU/threads), Hugging Face, downloads retomáveis com SHA-256, runtime `llama-server`, Ollama. |
| `codemind-skills` | Skills no formato `SKILL.md`, instalação (diretório, zip, git), atualização, categorias, verificação estática de segurança, ferramenta `skill`. |
| `codemind-mcp` | Cliente MCP (stdio e HTTP), ferramentas `mcp__servidor__ferramenta`, leitura de `.mcp.json`. |
| `codemind-updater` | Manifesto assinado (Ed25519) + SHA-256 por plataforma; instalação por AppImage, binário, instalador do SO ou Flatpak. |
| `codemind-app` | Serviços compartilhados: carrega tudo, inicia o servidor local, monta ferramentas e agentes. |

## Decisões técnicas

### Interface: egui/eframe
Rust puro, compila para Linux, Windows e macOS sem webview nem runtime extra,
renderização imediata leve, fácil de empacotar em Flatpak. Alternativas
consideradas: Tauri (depende de WebView do sistema, duas linguagens), Slint
(licença GPL/comercial para alguns usos), iced (API ainda instável).

### llama.cpp: processo `llama-server` gerenciado
O app executa o `llama-server` oficial como processo filho e usa sua API
compatível com OpenAI. Motivos:
- Os binários oficiais já trazem aceleração (CUDA via Vulkan, Metal, CPU com
  AVX) — compilar llama.cpp dentro do app multiplicaria o tempo de build e o
  tamanho do instalador por backend.
- Isolamento: uma falha no modelo não derruba a interface.
- Atualização do runtime independente do app.
O binário é procurado em `CODEMIND_LLAMA_SERVER`, ao lado do executável
(builds empacotados), no diretório de runtimes (baixado sob demanda com
verificação do SHA-256 publicado pelo GitHub) e no `PATH`. Ollama é opcional.

### Ferramentas nativas e por prompt
Modelos com template de chat que suporta ferramentas usam tool calling nativo
(`--jinja`). Para os demais, o agente descreve as ferramentas no prompt e lê
blocos `<tool_call>{...}</tool_call>`.

### Permissões
Cada chamada recebe um `Risk` (Safe, Moderate, High, Critical) calculado pela
ferramenta (caminho fora do projeto, arquivo sensível, padrões de comando
destrutivo). O `PermissionMode` (ReadOnly, Ask, AutoEdit, Trusted) e as listas
de permitir/negar decidem entre permitir, perguntar ou negar. Critical sempre
pergunta. Listas de permissão não se aplicam a comandos com encadeamento
(`;`, `&&`, `|`, redirecionamento).

### Verificação
O agente é instruído a verificar. Se alterar arquivos e encerrar sem executar
nenhum comando, recebe um lembrete automático (uma vez por pedido).

### Subagentes e paralelismo
A ferramenta `task` cria um subagente com contexto próprio. Subagentes
`explore` só têm ferramentas somente leitura e rodam em paralelo; `general`
roda em sequência. Profundidade máxima 2.

### Sessões, checkpoints e recuperação
A sessão é salva após cada etapa (`in_progress` marca execuções
interrompidas). Ao carregar, chamadas de ferramenta sem resultado recebem um
resultado "interrompido", e o usuário pode pedir para continuar. Antes da
primeira alteração de cada arquivo em um pedido, o conteúdo original é salvo
(checkpoint) e pode ser restaurado com "desfazer".

### Credenciais
Chaves vêm de variáveis de ambiente ou de `secrets.enc` (ChaCha20-Poly1305,
chave aleatória em `secrets.key`, ambos com permissão 0600). Nunca vão para o
`settings.toml`, sessões ou logs.

### Atualizações
`latest.json` assinado com Ed25519; a chave pública é embutida no build
(`CODEMIND_UPDATE_PUBKEY`). Sem chave, o app apenas informa novas versões.

### Privacidade
Sem telemetria. Requisições externas só ocorrem para: provedor de IA
escolhido, Hugging Face (busca/download de modelos), GitHub (runtime e
atualizações), servidores MCP configurados.
