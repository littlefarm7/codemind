# Tarefas

## Em andamento
- Fase 1: `codemind-llm`

## Pendentes
Veja `ROADMAP.md` para a lista completa por fase.

## Concluídas
- [x] Análise do ambiente (Rust 1.97, cmake, gcc, 4 CPUs, 15 GB RAM, sem GPU)
- [x] Workspace e `codemind-core` (8 testes)

## Próxima tarefa
Implementar `codemind-llm` (tipos + provedor OpenAI-compatível com streaming SSE).

## Limitações conhecidas do ambiente de desenvolvimento
- A rede de desenvolvimento não acessa `huggingface.co`: download real de modelos não pode ser testado aqui.
- Sem GPU nem display: a GUI é compilada e testada por lógica; não há teste visual interativo.
