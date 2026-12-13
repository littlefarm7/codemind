# Empacotamento e publicação

Nenhum pacote inclui modelos. O runtime do llama.cpp também é baixado sob demanda
(pasta de dados do usuário), então os pacotes ficam pequenos (~15 MB).

| Pasta | Conteúdo |
|---|---|
| `linux/` | `.desktop`, metainfo AppStream e ícone SVG (ID `io.github.littlefarm7.CodeMind`) |
| `flatpak/` | Manifesto Flatpak pronto para o Flathub |
| `appimage/` | Script que gera o AppImage com informação de atualização (zsync) |
| `windows/` | Fonte WiX do MSI, ícone e script PowerShell (MSI + ZIP portátil) |
| `macos/` | `Info.plist`, entitlements e script (app universal, DMG, PKG, assinatura, notarização) |
| `release/` | Gerador do manifesto de atualização `latest.json` |

O workflow `.github/workflows/release.yml` faz tudo isso ao enviar uma tag `v*`
e cria uma **release em rascunho**. A publicação é sempre manual.

## Linux: Flatpak

1. Instale as ferramentas:
   ```bash
   flatpak install flathub org.freedesktop.Sdk//24.08 org.freedesktop.Sdk.Extension.rust-stable//24.08 org.flatpak.Builder
   ```
2. Gere as fontes do Cargo para o build sem rede:
   ```bash
   python3 flatpak-cargo-generator.py Cargo.lock -o packaging/flatpak/cargo-sources.json
   ```
   (script em `flatpak/flatpak-builder-tools`, pasta `cargo/`).
3. Compile e instale para o seu usuário:
   ```bash
   flatpak run org.flatpak.Builder --user --install --force-clean build-dir packaging/flatpak/io.github.littlefarm7.CodeMind.yml
   ```
4. Abra:
   ```bash
   flatpak run io.github.littlefarm7.CodeMind
   ```

**Sandbox.** Pastas de projeto entram pelo portal de seleção de arquivos (sem acesso
amplo ao disco). Os comandos do agente (git, cargo, npm…) rodam no sistema
hospedeiro via `flatpak-spawn --host`, onde estão as ferramentas do usuário — o mesmo
modelo de outros IDEs no Flathub. Para manter tudo dentro do sandbox:

```bash
flatpak override --user --env=CODEMIND_FLATPAK_HOST=0 io.github.littlefarm7.CodeMind
```

**Flathub.** Para enviar: crie o pedido em `flathub/flathub` com o manifesto, troque a
fonte `type: dir` por `type: git` com `tag` e `commit` da versão e inclua o
`cargo-sources.json` gerado. As capturas de tela do metainfo apontam para `docs/screenshots/`.

## Linux: AppImage

```bash
packaging/appimage/build-appimage.sh
```

Gera `dist/CodeMind-<versão>-<arquitetura>.AppImage`. Para usar a CLI pelo AppImage:
`./CodeMind-….AppImage cli chat`.

## Windows: MSI e ZIP

Requisitos: Rust (toolchain MSVC) e WiX Toolset v3 (`choco install wixtoolset`).

```powershell
packaging\windows\build-windows.ps1
```

O MSI instala em *Arquivos de Programas*, cria atalhos no Menu Iniciar e (opcional) na
Área de Trabalho, adiciona `codemind` ao PATH (opcional) e aparece em *Aplicativos
instalados* para desinstalar. O runtime C é estático: não precisa do VC++ Redistributable.
Para assinar, defina `WINDOWS_CERT_PFX` e `WINDOWS_CERT_PASSWORD`.

## macOS: DMG e PKG

Requisitos: Xcode Command Line Tools.

```bash
packaging/macos/build-macos.sh
```

Gera um app universal (Apple Silicon + Intel), `dist/…-macos-universal.dmg` e `.pkg`
(o PKG também liga `codemind` em `/usr/local/bin`). Assinatura e notarização são
feitas quando as variáveis abaixo existem (no CI, vêm de *secrets*):

| Variável | Uso |
|---|---|
| `MACOS_SIGN_IDENTITY` | "Developer ID Application: …" (app e DMG) |
| `MACOS_INSTALLER_IDENTITY` | "Developer ID Installer: …" (PKG) |
| `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` | `notarytool` + `stapler` |

## Atualizações assinadas

O app só instala uma atualização se `latest.json` tiver assinatura válida para a chave
pública embutida no build **e** o arquivo baixado bater com o SHA-256 do manifesto.
Instalações via Flatpak são atualizadas pelo próprio Flatpak.

1. Gere o par de chaves uma única vez (guarde a privada fora do repositório):
   ```bash
   codemind update keygen
   ```
2. No GitHub, em *Settings → Secrets and variables → Actions*:
   - variável `CODEMIND_UPDATE_PUBKEY` = chave pública;
   - secret `CODEMIND_SIGNING_KEY` = chave privada.
3. Builds feitos com `CODEMIND_UPDATE_PUBKEY` definido embutem a chave.

Manualmente, depois de gerar os pacotes em `dist/`:

```bash
python3 packaging/release/make-manifest.py 0.2.0 dist notas.md
```

```bash
CODEMIND_SIGNING_KEY=... codemind update sign dist/latest.json
```

Envie `latest.json` e `latest.json.sig` junto com os pacotes na release.

## Publicar uma versão

1. Atualize `version` em `Cargo.toml`, a seção da versão no `CHANGELOG.md` (`## [x.y.z]`)
   e a lista `<releases>` do metainfo.
2. Crie e envie a tag `vX.Y.Z`.
3. Revise a release em rascunho criada pelo CI e publique.
