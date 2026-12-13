<p align="center"><img src="assets/codemind-512.png" width="112" alt="CodeMind"></p>

<h1 align="center">CodeMind</h1>

<p align="center">Agente de programação open source, multiplataforma, que roda modelos no seu computador.</p>

<p align="center"><img src="docs/screenshots/chat.png" width="860" alt="Chat do CodeMind"></p>

O CodeMind lê e altera o seu projeto, roda comandos e testes, planeja tarefas
com várias etapas e confere se o que fez funciona. Ele usa modelos GGUF
localmente via **llama.cpp** — sem conta e sem internet depois do download — e
também aceita **Ollama** ou a sua própria chave de **OpenAI, Anthropic, Gemini,
DeepSeek, OpenRouter** ou qualquer API compatível com OpenAI. Nada pago é
obrigatório. Não há telemetria.

## Recursos

- **Agente**: lê, busca, cria, edita e exclui arquivos; roda comandos, testes e Git;
  segue o ciclo planejar → executar → verificar → corrigir; mostra cada alteração como diff.
- **Permissões**: modos *Somente leitura*, *Perguntar*, *Editar automaticamente* e *Confiável*.
  Exclusões, comandos destrutivos, alterações fora do projeto, instalações com privilégio
  e envio de dados para fora sempre pedem confirmação. Listas de comandos permitidos/negados.
- **Desfazer**: cada pedido cria um checkpoint; um clique restaura os arquivos.
- **Tarefas e subagentes**: plano com progresso, histórico de atividade, subagentes de
  exploração em paralelo (somente leitura), retomada de conversas interrompidas.
- **Gerenciador de modelos**: detecta CPU/RAM/GPU, recomenda modelos que cabem na máquina,
  busca e baixa do Hugging Face (com retomada e SHA-256), importa GGUF, instala o
  `llama-server` oficial sob demanda. Avisa quando um modelo não vai rodar bem.
- **Skills** no formato `SKILL.md`, com análise de segurança antes de instalar.
- **MCP** (stdio e HTTP), **hooks** e **comandos personalizados** (`/nome`).
- **Interface gráfica** (chat, explorador de arquivos, código, diff, terminal, tarefas,
  modelos, skills, configurações, monitor de recursos, tema claro/escuro) e **CLI**.
- **Atualizações** verificadas por assinatura Ed25519 e SHA-256.
- **Credenciais** cifradas (ChaCha20-Poly1305) ou lidas de variáveis de ambiente.

## Capturas de tela

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/chat-permissao.png" alt="Pedido de permissão"><br><sub><b>Permissões</b> — comandos de risco pedem confirmação.</sub></td>
    <td width="50%"><img src="docs/screenshots/projetos.png" alt="Projetos"><br><sub><b>Projetos</b> — explorador de arquivos e visualização de código.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/tarefas.png" alt="Tarefas"><br><sub><b>Tarefas</b> — plano, checkpoints e histórico de atividade.</sub></td>
    <td><img src="docs/screenshots/modelos.png" alt="Modelos"><br><sub><b>Modelos</b> — hardware detectado e catálogo recomendado.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/skills.png" alt="Skills"><br><sub><b>Skills</b> — instruções reutilizáveis com análise de segurança.</sub></td>
    <td><img src="docs/screenshots/configuracoes.png" alt="Configurações"><br><sub><b>Configurações</b> — provedores, chaves cifradas e permissões.</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/terminal.png" alt="Terminal"><br><sub><b>Terminal</b> — comandos no diretório do projeto.</sub></td>
    <td><img src="docs/screenshots/tema-claro.png" alt="Tema claro"><br><sub><b>Tema claro</b> — também segue o tema do sistema.</sub></td>
  </tr>
</table>

## Instalação

Os pacotes ficam em [Releases](https://github.com/littlefarm7/codemind/releases).
Nenhum instalador inclui modelos: eles são baixados quando você escolhe.

| Sistema | Pacote |
|---|---|
| Linux | Flatpak (`io.github.littlefarm7.CodeMind`) ou AppImage |
| Windows 10/11 | Instalador `.msi` ou `.zip` portátil |
| macOS 11+ (Apple Silicon e Intel) | `.dmg` ou `.pkg` |

Para compilar a partir do código, veja [DEVELOPMENT.md](DEVELOPMENT.md).

## Primeiros passos

1. Abra o CodeMind e clique em **Abrir Projeto**.
2. Vá em **Gerenciador de Modelos**:
   1. Clique em **Instalar runtime** (baixa o `llama-server` do llama.cpp).
   2. Escolha um modelo marcado como **adequado** e clique em **Baixar**.
3. Volte ao **Chat** e escreva o que precisa. Exemplo: *"Analise este projeto e rode os testes"*.
4. Aprove ou negue cada ação de risco quando o cartão **Permissão necessária** aparecer.

Prefere um provedor na nuvem? Em **Configurações → Provedores de IA**, cole a sua chave,
clique em **Testar conexão** e depois em **Usar este provedor**.

## Linha de comando

```bash
codemind chat
```

```bash
codemind run "corrija os testes que falham"
```

```bash
codemind models catalog
```

```bash
codemind models download qwen2.5-coder-7b
```

```bash
codemind providers set-key openai
```

Use `codemind --help` para ver todos os comandos. Dentro do chat: `/help`, `/plan`,
`/mode`, `/tasks`, `/undo`, `/resume`, `/skills`.

## Instruções do projeto

O agente lê `CODEMIND.md`, `AGENTS.md`, `CLAUDE.md` ou `.codemind/instructions.md`
na raiz do projeto. Skills do projeto ficam em `.codemind/skills/` (ou `.claude/skills/`)
e servidores MCP do projeto em `.mcp.json`.

## Privacidade

O CodeMind só se conecta a: o provedor de IA escolhido, o Hugging Face (modelos),
o GitHub (runtime do llama.cpp e atualizações) e os servidores MCP que você configurar.

## Documentação

- [ARCHITECTURE.md](ARCHITECTURE.md) — módulos e decisões técnicas
- [DEVELOPMENT.md](DEVELOPMENT.md) — compilar, testar, contribuir com código
- [packaging/README.md](packaging/README.md) — gerar pacotes e publicar versões
- [ROADMAP.md](ROADMAP.md), [TASKS.md](TASKS.md), [CHANGELOG.md](CHANGELOG.md)
- [CONTRIBUTING.md](CONTRIBUTING.md)

## Licença

Dupla licença, à sua escolha: [MIT](LICENSE-MIT) ou [Apache-2.0](LICENSE-APACHE).
Modelos baixados têm licenças próprias, mostradas no gerenciador antes do download.
