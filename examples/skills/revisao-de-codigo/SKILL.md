---
name: revisao-de-codigo
description: Revisa alterações procurando bugs, casos de borda e falta de testes antes de um commit.
license: MIT OR Apache-2.0
metadata:
  category: Qualidade
  version: "1.0"
---

# Revisão de código

Use quando o usuário pedir uma revisão ou antes de criar um commit grande.

## Passos

1. Veja o que mudou com `git diff` (e `git diff --staged`).
2. Para cada arquivo alterado, procure:
   - erros de lógica e condições invertidas;
   - casos de borda: lista vazia, zero, `None`, entrada inválida;
   - tratamento de erros ausente ou que esconde falhas;
   - código duplicado que já existe no projeto.
3. Confira se existe teste cobrindo o comportamento novo. Se não existir, sugira um.
4. Rode os testes do projeto.

## Resposta

Liste os problemas do mais grave ao menos grave, cada um com arquivo, linha e
uma correção sugerida. Se não houver problemas, diga isso em uma linha.
