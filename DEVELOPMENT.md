# Desenvolvimento

## Requisitos
- Rust estável (1.80+): https://rustup.rs
- Linux: `pkg-config`, bibliotecas de desenvolvimento de X11/Wayland já
  presentes na maioria das distribuições (para a GUI).
- Opcional: `python3` (alguns testes usam servidores simulados).

## Compilar e testar
```bash
cargo build --workspace
```
```bash
cargo test --workspace
```
```bash
cargo run -p codemind-cli -- --help
```
```bash
cargo run -p codemind-gui
```

## Diretórios do app
`codemind paths` mostra onde ficam configurações, modelos, skills e sessões.
Para desenvolvimento isolado use `CODEMIND_HOME=/tmp/cm`.

## Variáveis de ambiente
| Variável | Uso |
|---|---|
| `CODEMIND_HOME` | Raiz única para config/dados/cache |
| `CODEMIND_LLAMA_SERVER` | Caminho de um `llama-server` específico |
| `CODEMIND_<ID>_API_KEY`, `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`… | Chaves de API |
| `HF_ENDPOINT` | Espelho do Hugging Face |
| `CODEMIND_LOG` | Nível de log (`info`, `debug`) |
| `CODEMIND_UPDATE_PUBKEY` (build) | Chave pública das atualizações |

## Testando com um modelo local
```bash
cargo run -p codemind-cli -- runtime install
```
```bash
cargo run -p codemind-cli -- models catalog
```
```bash
cargo run -p codemind-cli -- models download qwen2.5-coder-3b
```
```bash
cargo run -p codemind-cli -- models use Qwen2.5-Coder-3B-Instruct-Q4_K_M.gguf
```
```bash
cargo run -p codemind-cli
```

## Empacotamento
Veja `packaging/README.md`.

## Convenções
- `cargo fmt` e `cargo clippy --workspace` antes de enviar.
- Textos da interface em português; código e identificadores em inglês.
- Toda funcionalidade nova com teste (servidores simulados para rede).
