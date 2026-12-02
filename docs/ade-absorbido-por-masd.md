# Decisión: el Dev Engine (ADE) se absorbe en el Motor Agéntico (MASD)

**Fecha:** 02/12/2026 · **Decide:** Freddy Orozco · **Registro:** épica MASD-0031 en el portal

## Contexto
Había dos nombres para casi lo mismo. El **ADE** (ArchiTechIA Dev Engine, agosto 2026) fue el plano inicial: Graphify, memoria en Obsidian, Redis, Harness y Claude Code headless como ejecutor. El **MASD** (Motor Agéntico SDD) es lo que evolucionó y se usa: motor en Rust (`portalhub-motor`), Harness con 2 workers, fases con puertas de aprobación, verificador y PR por sprint, con OpenCode por HTTP directo.

## Decisión
Es un solo sistema: **MASD**. El ADE queda como historial. No se mueve código (todo corre ya en la KVM4); se registra la equivalencia y se trae lo que faltaba.

## Equivalencias (épicas ADE → MASD)
| ADE | MASD |
|---|---|
| Agent Identity & Registry | MASD-0028 fichas, alma y autonomía de agentes |
| Knowledge Graph | `graph-api` + `motor/mapa.rs` (MASD-0031-0002) y MASD-0011 Índice de Código |
| Agent Memory (Obsidian) | MASD-0009 Vault, MASD-0012 Retrieval, MASD-0028-0003 Memoria en capas |
| Harness | Integración con Harness (`harness.py`, `harness-api`, workers) |
| Agent Execution | Execution Engine y OpenCode GO (no Claude Code headless) |
| Backlog Bridge | `portalhub-motor` y motor de fases (MASD-0024) |
| Discord Bridge | MASD-0028-0005 conectores Telegram, correo y portal |
| Review & Approval | Verificador Sigma y PR por sprint |
| Documentation / Orquestación | Notas del proyecto, panel del Motor |

## Qué se trae al Motor (MASD-0031)
1. **Mapa de código (Graphify) en el contexto de las tareas.** Ya está cableado en `portalhub/src/motor/mapa.rs` para agentes CODE con repositorio y para investigar/revisar, solo para los repos con mapa (`portal`, `portalhub`); si el mapa falla, la tarea sigue sin él. Pendiente: probarlo con una tarea real y medir el efecto.
2. **Debate y revisión cruzada entre agentes.** El ADE dejó el sprint ADE-0007-0003 sin tareas. Pendiente de diseño.
3. **Cierre de las copias viejas del ADE en la KVM2** (graph, vault, harness): comparar, cerrar puertas 3010/8765/8766/8767 y retirarlas con aprobación.

## Qué NO se hace
- No se vuelve a Claude Code headless como motor: el actual guarda tokens, aplica verificación y no necesita un login manual.
- No se borra nada del ADE: la Solución se marca «absorbido por MASD» y sus épicas llevan el enlace a su equivalente.

## Estado verificado (02/12/2026, KVM4)
`graph-api`, `vault-api`, `harness-api`, `council-api`, `masd-worker-1/2` y Redis activos; backlog del ADE: 43 ítems en `DONE`.
