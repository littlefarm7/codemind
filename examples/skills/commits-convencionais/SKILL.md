---
name: commits-convencionais
description: Escreve mensagens de commit no padrão Conventional Commits a partir do diff.
license: MIT OR Apache-2.0
metadata:
  category: Git
  version: "1.0"
---

# Commits convencionais

Formato: `tipo(escopo opcional): resumo no imperativo`

Tipos: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `perf`, `build`, `ci`.

## Passos

1. Leia `git diff --staged` (ou `git diff` se nada estiver preparado).
2. Escolha o tipo pelo efeito principal da mudança.
3. Resumo com até 72 caracteres, sem ponto final.
4. Se a mudança quebra compatibilidade, adicione `!` após o tipo e um rodapé
   `BREAKING CHANGE:` explicando o impacto.
5. Mostre a mensagem ao usuário antes de executar `git commit`.
