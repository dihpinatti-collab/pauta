# DESIGN.md — Tokens e Regras Visuais do Pauta

> Nota: na ausência do `DESIGN.md` externo na máquina local, este documento consolida exatamente os tokens, cores, formas e regras especificadas no briefing do projeto. Caso o arquivo original seja fornecido depois, basta substituí-lo e alinhar `src/styles/tokens.css`.

## 1. Tokens de Cor
| Token | Valor | Uso |
|---|---|---|
| `--accent` | `#5B7C99` | Destaque azul-névoa (bordas de foco, links, seleção sutil, acentos) |
| `--accent-fill` | `#46647F` | Preenchimentos com texto branco (botão primário, carimbo/pill ativo, foco forte) |
| `--accent-soft` | `rgba(91, 124, 153, 0.12)` | Fundo de item selecionado na lista/lateral |
| `--frame-glass` | `rgba(241, 244, 248, 0.84)` | Vidro translúcido exclusivo da moldura externa |
| `--surface-paper` | `#FFFFFF` | Área de leitura e miolo do livro de protocolo (100% opaco) |
| `--surface-subtle` | `#F7F8FA` | Cabeçalho de tabela, agrupador de dia, barra secundária |
| `--ink-primary` | `#1C242B` | Texto principal |
| `--ink-secondary` | `#52606D` | Metadados, prévia, rótulos |
| `--ink-muted` | `#7B8794` | Carimbos discretos, desativados ("Em breve") |
| `--border-hairline` | `#D9E0E7` | Divisórias finas e molduras internas |
| `--danger` | `#9B3B3B` | Ação isolada Excluir (e confirmação de 2º clique na v1) |
| `--stamp-ink` | `#46647F` | Tinta do carimbo "RECEBIDO Nº" |

## 2. Tipografia
- **Interface e leitura:** `'Segoe UI Variable', 'Segoe UI', system-ui, -apple-system, sans-serif`
- **Protocolo, horas e carimbos:** `'Cascadia Mono', 'Consolas', ui-monospace, monospace` com `font-variant-numeric: tabular-nums`
- **Escala:** 11px (carimbos/status), 12px (menus/cabeçalhos), 13px (lista/lateral), 14px (corpo de leitura), 17px (assunto no painel de leitura).

## 3. Raios, Sombras e Vidro
- `--radius-xs`: `3px` (carimbos, badges)
- `--radius-sm`: `6px` (botões, inputs, linhas selecionadas)
- `--radius-md`: `10px` (diálogos/modais)
- `--shadow-window`: `0 10px 30px rgba(20, 32, 46, 0.14)`
- `--shadow-modal`: `0 18px 48px rgba(20, 32, 46, 0.24)`
- **Regra do vidro:** `backdrop-filter: blur(14px)` aplica-se **somente à moldura** (barra de título listrada, barra de menus, lateral e barra de status). A área de leitura e a lista do livro de protocolo são sempre opacas (`#FFFFFF`), nunca translúcidas.

## 4. Regras Nomeadas
1. **Barra de título listrada:** faixas horizontais finas em tom frio (`repeating-linear-gradient`) inspiradas em papelaria clássica de protocolo.
2. **Marcas por forma, nunca por cor:**
   - **Outlook / Hotmail:** quadrado preenchido (`square`, 8x8 px)
   - **Gmail:** anel vazado (`ring`, círculo 9x9 px sem preenchimento, borda 1.7px)
   - **IMAP genérico:** losango preenchido (`diamond`, quadrado rotacionado 45°)
   - Todas as marcas usam tinta neutra (`currentColor` / `--ink-secondary` ou `--accent-fill` quando selecionada), garantindo distinção independente de cor.
3. **Excluir isolado:** botão `Excluir` fica separado à direita das ações principais (`Responder`, `Encaminhar`, `Arquivar`) por um espaçador/divisor visual; exige segundo clique de confirmação (na v0 fica desativado/informativo; ativo na v1).
4. **Carimbo RECEBIDO Nº:** selo tipográfico em caixa alta monoespaçada no cabeçalho de leitura (`RECEBIDO Nº 00042`), acompanhado do carimbo local `LIDO hh:mm` quando aberto.
5. **Aba Agente:** `Agente · Ctrl+J` sempre visível na borda/lateral, desativada, exibindo `Em breve`.
