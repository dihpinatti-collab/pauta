---
name: Pauta
description: A quiet page per client meeting. Notes, live questions and minutes share one sheet of white paper, with the recording controls floating over it.
colors:
  paper: "#FFFFFF"
  side: "#F7F7F5"
  sunk: "#ECEAE7"
  ink: "#32302C"
  ink-2: "#65635E"
  ink-side: "#55534E"
  ghost: "#75726C"
  line: "#E8E7E4"
  edge: "#D9D7D3"
  hover: "rgba(50,48,44,.06)"
  press: "rgba(50,48,44,.1)"
  blue: "#1F6BB8"
  blue-deep: "#1A5893"
  blue-wash: "#E9F2FB"
  blue-line: "#CFDFF0"
  red: "#B9332B"
  red-wash: "#FCEBE9"
  amber: "#7D5200"
  amber-wash: "#FBF3DB"
  green: "#2C684B"
  green-wash: "#EAF3ED"
typography:
  sans: "Segoe UI Variable Text, Segoe UI, system-ui, -apple-system, sans-serif"
  numeral: "Cascadia Mono, Consolas, ui-monospace, monospace"
---

# Design System: Pauta

The source of truth for values is `src/styles/tokens.css`. This document says what they are for.

## Overview

The user is in a call with a client and glances at Pauta for a second at a time. The app is a **page**, not a control panel: one meeting is one page, and it is the same page before, during and after the recording. What changes is what the page offers, never where the user is.

It replaces the earlier world (classic menu bar, glass, receipt stamps, a three-step screen). The user asked for an experience closer to Notion on 2026-12-16 and approved a clickable prototype.

**Principles**
1. **One page per meeting.** No steps, no modes, no "review screen". Recording is something that happens to the page.
2. **Write anywhere, sort later.** The cursor is always welcome. `/` inserts a block, `#`, `-` and `[]` work as typed.
3. **Time is the thread.** Every note taken while recording carries its time, and the time leads to what was being said.
4. **One click, with a way back.** "Encerrar" acts at once, and the toast offers "Continuar gravando". Only deletion and paid work ask first.
5. **Say the problem, hand over the fix.** A warning always sits next to the button that solves it.

## Colors

Warm neutrals on white, and one hue per meaning.

- **Paper** is the page. **Side** is the sidebar. **Sunk** is for empty meters and counters. Nothing is translucent, and there are no gradients.
- **Ink** for text, **Ink 2** for secondary text, **Ink Side** for sidebar items, **Ghost** for empty titles and placeholders. All of them hold AA on their surface.
- **Blue** acts and cites: the primary button, links, focus, the unread dot and the citation block. Nothing else is blue.
- **Red** records and destroys: the live dot, the recording row, "Encerrar", "Excluir".
- **Amber** warns: the "Não revisado" tag and every "this will not work as you expect" line.
- **Green** is finished or healthy: "Ata aprovada", "Respondida", sound on the meters.

**The Wash Rule.** A colored surface is always the wash of its hue with text in the full hue. Solid color is only for the primary button and the live dot.

## Typography

Segoe UI Variable for everything, because this is a Windows 11 app. Cascadia Mono only for clocks, times, dates in columns, counts and amounts.

- Page title: 32px, 700, tight tracking. Section headings inside the page: 18 to 20px, 650.
- Page body and notes: 15 to 16px with generous leading. Interface: 14px. Labels and secondary lines: 13px, never below 12px.
- Sentence case everywhere. No uppercase labels, no letterspaced eyebrows.

## Elevation

Flat. Parts are separated by space first and by a 1px **Line** second. Only what really floats has a shadow (`--float`): the dock, menus, dialogs, the toast. Radii are 5 to 6px on controls, 8px on blocks, 10 to 12px on what floats.

## Layout

- **Sidebar**, 236px: the recording row (only while recording), search, "Nova reunião", Reuniões (Todas, Perguntas pendentes), Recentes, Apoio (E-mail, Base de normas, Treinamento, Preferências, Mais) and, at the foot, the sync state and any running job.
- **Top bar**: the breadcrumb on the left; on the right the actions of the current screen ("…" and the panel toggle on a meeting, the mail actions in E-mail).
- **Page**: a readable column in the center.
- **Side panel**: Perguntas and Conversa. It can be hidden, and the page takes the space.
- At 1180px the columns tighten. At 980px the side panel goes under the page and opens only when asked, and E-mail shows either the list or the message. The smallest window is 820 by 600.

The window frame is the native Windows one. The app does not draw a title bar, so snap layouts, the system menu and Alt+F4 work as in any other program. Closing hides the window to the tray.

## Components

### Meeting page
Title (editable in place, "Sem título" in Ghost when empty), then the properties as label and value rows: Cliente, Onde, Quando, Participantes, Escopo, Situação. They look like text and become fields on click. Below them comes what the moment needs: the recording block before, nothing during, the minutes after. Then the notes, and the client's e-mails at the end.

### Recording block (before)
One Side-colored block with "Gravar", the state of the microphone, of the computer sound and of the transcription, each problem in amber with its button, and the LGPD notice as plain text. Clicking "Gravar" confirms that the participants were told.

### Notes
Blocks: text, heading, list, to-do and client question. While recording, each block shows its time in the left margin; clicking it opens Conversa at that moment. The `/` menu filters as you type and works with arrows and Enter. A question block becomes an entry in Perguntas, marked "Anotada por você".

### Dock (during)
A floating bar at the bottom center of the page: live dot, clock, microphone and computer meters, "Pausar", "Encerrar" and the button for the mini window. When the microphone is silent, "Sua voz não está sendo gravada." and "Trocar o microfone" sit right above it. The toast rises above the dock.

### Questions and citation
A question is text, not a card: time, who asked, the "Não revisado" tag, the question in 650, the answer, and the **citation** in a Blue Wash block with the reference and the literal excerpt. Actions are quiet text buttons under it. Questions are separated by a Line.

**The Cited-or-Refused Rule.** Every answer carries a citation and the "Não revisado" tag. With no source, one Ink 2 line says so and the question stays among the pending ones.

### Minutes
A bordered block on the page. It shows the progress of the transcription, then "Copiar o pedido para o Claude", then the draft with "Editar" and "Aprovar". Approval happens only here.

### Mini window
348px wide, in the bottom right corner, always on top, outside screen capture. Idle: client, notice, "Gravar". Recording: one row with the clock, the meters, pause, stop and "open the page"; the last question with its answer; the last line of the conversation; and "Anotar…", which writes on the meeting page. It is as tall as its content.

### Taskbar
A red dot over the Pauta taskbar button while recording.

### Table, menus, dialogs, toast
- The meeting list is a table with the views Todas, Por cliente and Com pendência. Rows are 40px with a Line between them. A state is one tag.
- Menus are white, 6px radius rows, with the shortcut on the right and destructive items last, after a separator.
- Dialogs are for settings and for confirming something that cannot be undone. Cancel, then the primary, on the right.
- The toast is dark ink, one sentence, with one action when there is a way back (10s instead of 2.6s).

### App icon
A desk microphone whose head is an @: meetings and e-mail in one sign (the user's own sketch, 2026-12-15). White strokes on a dark navy tile (`#34495E` to `#1B2836`) with a thin lighter edge, so the tile does not vanish on a dark taskbar. This is the one place the navy appears. `src-tauri/icons/gerar.py` draws every size. Below 40px the drawing changes: the @ grows and stands straight on its base, without the U-shaped cradle, because both together blur into rings. The title bar, taskbar and tray each get the exact pixel size; Windows never rescales them.

### Motion
One easing, `--ease`, and short times. Motion shows that something arrived or left; nothing moves while the user is reading. `prefers-reduced-motion` removes it.

## Do's and Don'ts

- **Do** keep the user on the same page when the state changes.
- **Do** put the fix beside the warning.
- **Do** tell accounts apart by shape (square, circle, diamond), never by color alone.
- **Do** keep every control reachable by keyboard, with a visible blue focus ring.
- **Don't** open a dialog for something that can be undone.
- **Don't** add cards, badges or counters to fill space. An empty page is an invitation to write.
- **Don't** show an answer without its source, or hide that nobody has reviewed it.
- **Don't** bring back glass, gradients, stamps, uppercase labels or a drawn menu bar.
