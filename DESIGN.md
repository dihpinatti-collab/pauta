---
name: Pauta
description: Consolidated e-mail inbox kept as a mail register under glass, with a tax-reform agent in a side drawer.
colors:
  stamp: "#5B7C99"
  stamp-deep: "#46647F"
  stamp-primary-top: "#52728E"
  stamp-primary-hover: "#4D6C88"
  stamp-tint: "#E7EEF4"
  stamp-soft: "#DCE6EE"
  row-hover: "#F3F7FA"
  urgent: "#9C2B2B"
  urgent-deep: "#7A1F1F"
  done: "#2E6A4E"
  warn: "#8A5A12"
  chrome-glass: "rgba(236,241,245,.74)"
  chrome-solid: "#ECF1F5"
  menubar-glass: "rgba(255,255,255,.55)"
  drawer-glass: "rgba(245,248,250,.82)"
  dialog-glass: "rgba(240,244,247,.86)"
  chrome-hi: "#FFFFFF"
  chrome-lo: "#C9D1D9"
  chrome-edge: "#B3BCC6"
  button-face-low: "#F1F5F8"
  button-pressed: "#E2E9EF"
  tab-inactive: "rgba(220,228,235,.7)"
  tab-selected: "#F6F9FB"
  desk-mist: "#D7E1EA"
  desk-glow: "#F7FAFC"
  desk-haze: "#E9EEF5"
  desk-shade: "#BFCFDD"
  paper: "#FFFFFF"
  paper-alt: "#F5F8FA"
  rule: "#E1E7EC"
  row-rule: "#EEF2F5"
  scroll-thumb: "#C9D3DC"
  ink: "#1C2026"
  ink-2: "#48505A"
  ink-3: "#5A636E"
  toast-ink: "rgba(28,32,38,.88)"
typography:
  headline:
    fontFamily: "-apple-system, BlinkMacSystemFont, SF Pro Text, Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "20px"
    fontWeight: 650
    lineHeight: 1.3
    letterSpacing: "-0.01em"
  title:
    fontFamily: "-apple-system, BlinkMacSystemFont, SF Pro Text, Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 600
    lineHeight: "20px"
    letterSpacing: "0.005em"
  body-reading:
    fontFamily: "-apple-system, BlinkMacSystemFont, SF Pro Text, Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "15px"
    fontWeight: 400
    lineHeight: 1.6
  body:
    fontFamily: "-apple-system, BlinkMacSystemFont, SF Pro Text, Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.45
  body-dense:
    fontFamily: "-apple-system, BlinkMacSystemFont, SF Pro Text, Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "12.5px"
    fontWeight: 400
    lineHeight: 1.45
  caption:
    fontFamily: "-apple-system, BlinkMacSystemFont, SF Pro Text, Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.45
  label:
    fontFamily: "-apple-system, BlinkMacSystemFont, SF Pro Text, Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "11px"
    fontWeight: 600
    lineHeight: 1.45
    letterSpacing: "0.06em"
  numeral:
    fontFamily: "ui-monospace, SF Mono, Cascadia Mono, Menlo, Consolas, monospace"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.45
    fontFeature: "tnum"
  stamp:
    fontFamily: "ui-monospace, SF Mono, Cascadia Mono, Menlo, Consolas, monospace"
    fontSize: "11px"
    fontWeight: 400
    lineHeight: 1.35
    letterSpacing: "0.04em"
  stamp-number:
    fontFamily: "ui-monospace, SF Mono, Cascadia Mono, Menlo, Consolas, monospace"
    fontSize: "15px"
    fontWeight: 700
    lineHeight: 1.35
    letterSpacing: "0.06em"
rounded:
  none: "0px"
  xs: "3px"
  sm: "4px"
  md: "6px"
  control: "7px"
  lg: "8px"
  window: "10px"
  full: "50%"
spacing:
  u0-5: "4px"
  u1: "8px"
  u1-5: "12px"
  u2: "16px"
  u2-5: "20px"
  u3: "24px"
  u4: "32px"
  u6: "48px"
components:
  menubar:
    backgroundColor: "{colors.menubar-glass}"
    textColor: "{colors.ink}"
    typography: "{typography.body}"
    height: "26px"
    padding: "0 8px"
  menubar-item-hover:
    backgroundColor: "{colors.stamp-deep}"
    textColor: "{colors.paper}"
    rounded: "5px"
    height: "22px"
    padding: "2px 10px"
  window:
    backgroundColor: "{colors.chrome-glass}"
    rounded: "{rounded.window}"
  titlebar:
    textColor: "{colors.ink}"
    typography: "{typography.title}"
    height: "28px"
  titlebar-plate:
    backgroundColor: "{colors.chrome-solid}"
    rounded: "{rounded.sm}"
    padding: "0 12px"
  toolbar:
    padding: "8px 12px"
  button:
    backgroundColor: "{colors.chrome-hi}"
    textColor: "{colors.ink}"
    typography: "{typography.body}"
    rounded: "{rounded.control}"
    height: "28px"
    padding: "0 12px"
  button-hover:
    backgroundColor: "{colors.paper}"
  button-active:
    backgroundColor: "{colors.button-pressed}"
  button-primary:
    backgroundColor: "{colors.stamp-deep}"
    textColor: "{colors.paper}"
    rounded: "{rounded.control}"
    height: "28px"
    padding: "0 12px"
  button-primary-hover:
    backgroundColor: "{colors.stamp-primary-hover}"
  button-primary-active:
    backgroundColor: "{colors.stamp-deep}"
  button-danger:
    backgroundColor: "{colors.chrome-hi}"
    textColor: "{colors.urgent}"
    rounded: "{rounded.control}"
    height: "28px"
  button-danger-armed:
    backgroundColor: "{colors.urgent}"
    textColor: "{colors.paper}"
    rounded: "{rounded.control}"
    height: "28px"
  search-field:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.control}"
    height: "28px"
    width: "280px"
    padding: "0 10px"
  sidebar:
    width: "224px"
    padding: "12px 0"
  sidebar-item:
    textColor: "{colors.ink}"
    rounded: "{rounded.md}"
    height: "28px"
    padding: "0 8px"
  sidebar-item-account:
    height: "40px"
  sidebar-item-selected:
    backgroundColor: "{colors.stamp-deep}"
    textColor: "{colors.paper}"
    rounded: "{rounded.md}"
  ledger-header:
    backgroundColor: "{colors.paper-alt}"
    textColor: "{colors.ink-2}"
    typography: "{typography.caption}"
    height: "26px"
  ledger-group:
    backgroundColor: "{colors.paper-alt}"
    textColor: "{colors.ink-2}"
    typography: "{typography.label}"
    padding: "4px 12px"
  ledger-row:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    typography: "{typography.body}"
    height: "34px"
  ledger-row-hover:
    backgroundColor: "{colors.row-hover}"
  ledger-row-selected:
    backgroundColor: "{colors.stamp-deep}"
    textColor: "{colors.paper}"
  reading-pane:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    typography: "{typography.body-reading}"
    padding: "24px 32px 40px"
  receipt-stamp:
    backgroundColor: "{colors.stamp-tint}"
    textColor: "{colors.stamp}"
    typography: "{typography.stamp}"
    rounded: "{rounded.sm}"
    padding: "6px 10px 5px"
  agent-tab:
    textColor: "{colors.ink-2}"
    width: "30px"
  drawer:
    backgroundColor: "{colors.drawer-glass}"
    width: "400px"
  drawer-tab:
    backgroundColor: "{colors.tab-inactive}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "4px 14px"
  drawer-tab-selected:
    backgroundColor: "{colors.tab-selected}"
  drawer-box:
    backgroundColor: "{colors.paper}"
    rounded: "{rounded.lg}"
    padding: "12px"
  citation:
    backgroundColor: "{colors.stamp-tint}"
    textColor: "{colors.ink}"
    typography: "{typography.body-dense}"
    rounded: "{rounded.md}"
    padding: "8px 10px"
  seal-unreviewed:
    textColor: "{colors.warn}"
    typography: "{typography.stamp}"
    rounded: "{rounded.none}"
    padding: "2px 6px"
  refusal:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink-2}"
    typography: "{typography.body-dense}"
    padding: "12px"
  dialog:
    backgroundColor: "{colors.dialog-glass}"
    rounded: "{rounded.window}"
    width: "520px"
    padding: "20px 24px"
  provider-card:
    backgroundColor: "{colors.paper}"
    rounded: "{rounded.lg}"
    padding: "10px 12px"
  provider-card-checked:
    backgroundColor: "{colors.stamp-tint}"
  field-input:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.md}"
    height: "28px"
    padding: "0 8px"
  status-bar:
    textColor: "{colors.ink-2}"
    typography: "{typography.caption}"
    height: "26px"
    padding: "0 14px"
  toast:
    backgroundColor: "{colors.toast-ink}"
    textColor: "{colors.paper}"
    typography: "{typography.body}"
    rounded: "{rounded.lg}"
    padding: "8px 14px"
---

# Design System: Pauta

## Overview

**Creative North Star: "The Mail Register, Under Glass"**

Pauta is a single desktop window that behaves like an office's incoming-mail register. Every message from every account (Outlook, Gmail, IMAP) is entered in one ledger with its account mark and arrival time, and opening it strikes a receipt stamp. There are no protocol numbers: the director asked for none (2026-12-11), so nothing invents an identifier the mail does not have. Half of the frame is still classic Mac: a menu bar across the top, pinstriped dialog title bars, 1px structure lines between regions, mono times and dates. The other half is modern Apple: the window, menu bar, drawer and dialogs are frosted glass over a sky-mist desk, corners are softly rounded, and shadows are diffuse and blue-grey.

The window is for a tax-firm director who reads it between and during video calls, so nothing in it competes for attention. Opaque white paper carries the content. Light glass chrome frames it. One misty-blue stamp ink marks what is selected, what is new, what is primary and what is official. Red, green and amber only report state. The agent lives in a collapsible glass drawer on the right edge and speaks only in cited, sealed answers.

The world refuses the Gmail clone: coloured avatars, pill labels and AI summaries in the list. Mail is shown as it arrived.

**Key Characteristics:**
- Frosted glass chrome (window, menu bar, drawer, dialog) over a sky-mist desk; opaque white paper inside.
- One misty-blue stamp ink for selection, unread marks, primary action, focus and stamps; its deep shade carries every white-on-accent fill.
- Classic structure kept: menu bar, pinstriped dialog title bars, 1px lines between regions. Window controls are never classic: they are the ones Windows users know (see Window and title bar).
- Monospace tabular numerals for every time, date and count. No protocol numbers anywhere.
- A soft corner scale (3, 4, 6, 7, 8, 10px) with circles reserved for status dots.
- Signature gesture: the receipt stamp (Recebido, time, date, account), struck once when a new mail is first opened.

## Colors

A cool, airy blue-grey system: sky-mist desk, translucent pale chrome, white paper, a single misty-blue ink and three state colours.

### Primary
- **Misty Stamp Blue** (`stamp`): the accent as a mark and an outline. Focus outline, unread dot, account marks, the receipt stamp, the citation reference line, the checked provider card's border.
- **Deep Stamp Blue** (`stamp-deep`): the accent as a fill. Selected ledger row, selected source-list item, menu-bar hover, the primary button's lower gradient stop and border. Every white label on the accent sits on this shade.
- **Primary Top** (`stamp-primary-top`) and **Primary Hover** (`stamp-primary-hover`): the primary button's gradient top stop and its flat hover fill.
- **Stamp Wash** (`stamp-tint`): the ink at its faintest. Citation background, the detected-question highlight in the transcript, the arrival flash on a new row, the checked provider card, the stamp's paper wash.
- **Stamp Mist** (`stamp-soft`): secondary text (the account address) inside a selected source-list item.
- **Ledger Hover** (`row-hover`): blue-leaning near-white for hovered ledger rows only.

### Secondary
- **Docket Red** (`urgent`): urgent flag text in the ledger, the Delete button's text, the armed Delete fill, the live-recording dot and its halo, field errors. **Docket Red Deep** (`urgent-deep`) is the armed Delete border.
- **Filed Green** (`done`): replied tick in the ledger, the sync dot, the LGPD notice shield.
- **Caution Amber** (`warn`): the "Não revisado" seal, the low-quota warning, the "Mockup · dados de exemplo" status note.

### Neutral
- **Chrome Glass** (`chrome-glass`): the window body. Title bar, toolbar, sidebar, agent tab and status bar are transparent and read through it.
- **Chrome Solid** (`chrome-solid`): the opaque plate behind the window title, interrupting the pinstripes.
- **Menu Bar Glass** (`menubar-glass`), **Drawer Glass** (`drawer-glass`), **Dialog Glass** (`dialog-glass`): the other three glass panes, each a little more opaque than the last surface below it.
- **Chrome Highlight** (`chrome-hi`): the 1px top highlight on raised controls and the top of the button face.
- **Chrome Line** (`chrome-lo`): 1px structure lines between chrome regions (under title bar and toolbar, beside sidebar and ledger, above status bar and dialog foot), toolbar separators, the paused recording dot.
- **Chrome Edge** (`chrome-edge`): borders of buttons, fields, drawer tabs, provider cards, and the dashed refusal.
- **Button Face Low** (`button-face-low`): bottom of the push-button gradient. **Button Pressed** (`button-pressed`): pushed button face.
- **Unselected Tab** (`tab-inactive`) and **Selected Tab** (`tab-selected`): the drawer's folder tabs.
- **Desk Mist** (`desk-mist`): the desktop base, lit by three soft radial glows: **Desk Glow** (`desk-glow`) top left, **Desk Haze** (`desk-haze`) upper right, **Desk Shade** (`desk-shade`) bottom right.
- **Paper** (`paper`): ledger rows, reading pane, transcript, answers, recording row, law list, fields, provider cards.
- **Paper Alt** (`paper-alt`): ledger header, day-group bars, attachment chips, keyboard hint, scrollbar track.
- **Rule** (`rule`): hairlines inside paper. **Row Rule** (`row-rule`): the lighter line between ledger rows and law-list items. **Scroll Thumb** (`scroll-thumb`): scrollbar thumb.
- **Ink** (`ink`), **Ink 2** (`ink-2`), **Ink 3** (`ink-3`): primary text, secondary text and labels, tertiary text (times, metadata labels, placeholders).
- **Toast Ink** (`toast-ink`): the translucent ink fill of the toast.

### Named Rules
**The One Ink Rule.** Misty Stamp Blue is the only hue that means "this". Selection, primary action, focus, unread and official marks all use it, in its mark shade (`stamp`) or its fill shade (`stamp-deep`), and nothing decorative ever does. A second accent hue does not exist.

**The Deep Fill Rule.** White text on the accent sits on Deep Stamp Blue, never on Misty Stamp Blue. The lighter shade marks, outlines and tints; the deeper shade fills.

**The State-Only Colour Rule.** Red, green and amber report a state (urgent, replied or connected, unreviewed or low quota). They are never decoration, never a category and never an account identity.

**The Shape-Not-Hue Accounts Rule.** Accounts are told apart by a 12px mark in stamp ink: filled square for Outlook, ring for Gmail, outlined diamond for IMAP. Never by colour, never by avatar.

## Typography

**Display Font:** none. The window has no display tier.
**Body Font:** the platform UI face: -apple-system, BlinkMacSystemFont, SF Pro Text, Segoe UI Variable Text, Segoe UI, system-ui, sans-serif.
**Label/Mono Font:** ui-monospace, SF Mono, Cascadia Mono, Menlo, Consolas, monospace.

**Character:** The platform face (SF Pro on Mac, Segoe UI Variable on Windows) makes Pauta read as a native application, not a web page, rendered antialiased. The monospace carries the ledger: numbers, clocks and stamps line up like a typed register.

### Hierarchy
- **Headline** (650, 20px, 1.3, -0.01em): the open e-mail's subject in the reading pane, balanced, max 28em. The largest type in the window.
- **Title** (600, 13px, 20px line, 0.005em): dialog titles, centred on the Chrome Solid plate over the pinstripes.
- **Body Reading** (400, 15px, 1.6): the e-mail body, pre-wrapped as received, max 68ch.
- **Body** (400, 13px, 1.45): all UI text: menus, buttons, ledger rows, sidebar, metadata. Unread sender and subject rise to weight 650; read subjects sit at 500.
- **Body Dense** (400, 12.5px): agent drawer copy: transcript, citation, refusal.
- **Caption** (400, 12px): ledger header, status bar, attachments, quota lines, notices, field errors.
- **Label** (600, 11px, 0.06em, uppercase): source-list group headings ("Contas", "Pastas") and drawer section headings. Day-group bars use the same size at 0.04em, sentence case.
- **Numeral** (mono, 12px, tabular): times, dates, counts, the recording clock, the port field.
- **Stamp** (mono, 11px, 0.04em, uppercase; time line 15px, 700, 0.06em): the receipt stamp and the "Não revisado" seal.

### Named Rules
**The Ledger Numeral Rule.** Every number a person might compare (time, date, count, clock) is set in the monospace with tabular figures. Proportional digits never appear in a column.

**The No Display Rule.** Nothing in the window is larger than the 20px subject line. Chrome never enlarges type to make a point; emphasis comes from weight and stamp ink.

## Layout

One window on a desk. A 26px glass menu bar spans the top of the screen, above the desk. The desk pads the window by 16px (20px at the bottom). Above it, in the installed app, sits the native Windows title bar. Inside the window, top to bottom: the toolbar (8px by 12px padding), the body, and the 26px status bar.

The app opens in Reuniões. The body is the source list (224px fixed) plus one area that depends on the section:
- **Reuniões, list:** the meeting ledger takes the whole width beside the source list. There is no reading pane.
- **Reuniões, a meeting open:** the ledger is replaced by one meeting screen, full width, on opaque paper (28px by 40px padding). There is no drawer and no vertical tab.
- **E-mail:** mail ledger (46% of the body, minimum 420px) and reading pane (fills the rest).

The toolbar is a three-part grid: actions on the left, the step control centred, the search on the right.

The ledger is a five-column grid: unread dot (26px), account mark (28px), sender (120 to 170px), subject with preview (fluid), time (64px, right-aligned). Rows are 34px. Day groups ("Hoje — quinta, 11 de dezembro") are sticky bars.

Spacing runs on an 8px unit (`--u`) with 4px half-steps: 4, 8, 12, 16, 20, 24, 32, 48.

Responsive behaviour:
- At 1100px and below the ledger takes 50% with no minimum.
- At 820px and below the desk padding drops to 0 and the window loses its radius and side borders. The menu items, the sync status and the sidebar hide, and the ledger takes the full width. Rows become two lines (dot, mark, sender, time; then the subject at 12.5px). Opening a mail swaps the ledger for the reading pane, with a "Lista" back button in the toolbar, and the reading padding drops to 16px. The drawer is capped at the viewport minus the tab.
- The reading pane is a container. Below 600px of its own width, the stamp moves above the subject and the padding drops to 20px.

## Elevation & Depth

Hybrid, and strictly divided. Chrome is glass: translucent fills with `saturate(1.5) blur(28px)` behind them, so the sky-mist desk glows through. Paper is opaque and flat. Only the things that float cast shadows: the window on the desk, the open drawer, the dialog and the toast. Every shadow is a soft blue-grey, never black. Inside a paper pane nothing casts a shadow; separation there is a hairline rule. Raised controls keep one classic cue: a 1px white highlight on their top edge.

### Shadow Vocabulary
- **Window float** (`box-shadow: inset 0 1px 0 rgba(255,255,255,.9), 0 28px 70px rgba(52,78,104,.20), 0 3px 10px rgba(52,78,104,.10)`): the main window on the desk.
- **Dialog float** (`box-shadow: 0 30px 80px rgba(52,78,104,.30), 0 4px 12px rgba(52,78,104,.12)`): modal dialogs, over a backdrop of `rgba(200,214,226,.45)` with a 3px blur.
- **Drawer cast** (`box-shadow: -16px 0 40px rgba(52,78,104,.16)`): the open agent drawer over the reading pane.
- **Toast** (`box-shadow: 0 10px 30px rgba(52,78,104,.3)`): transient confirmation on Toast Ink.
- **Control raised** (`box-shadow: inset 0 1px 0 #fff, 0 1px 2px rgba(52,78,104,.10)`): push buttons.
- **Primary raised** (`box-shadow: inset 0 1px 0 rgba(255,255,255,.25), 0 1px 3px rgba(70,100,127,.30)`): the primary button.
- **Control pressed** (`box-shadow: inset 0 1px 2px rgba(52,78,104,.18)`): button active.
- **Field inset** (`box-shadow: inset 0 1px 2px rgba(52,78,104,.10)`; `.08` on dialog and ask inputs): search field and text inputs.
- **Toolbar highlight** (`box-shadow: inset 0 1px 0 rgba(255,255,255,.7)`): the toolbar's top edge.
- **Etched separator** (`background: var(--chrome-lo); box-shadow: 1px 0 0 rgba(255,255,255,.8)`): toolbar separators.
- **Live halo** (`box-shadow: 0 0 0 3px rgba(156,43,43,.18)`): the recording dot on the Agent tab.

### Named Rules
**The Glass Chrome Rule.** Translucency and backdrop blur belong to chrome only: the window body, the menu bar, the agent drawer, the dialog and its backdrop, the toast. Paper and reading surfaces (ledger rows, reading pane, transcript, answers, citations, fields) are always opaque. The sticky day-group bar is the one paper-side exception, at 92% opacity with an 8px blur, so scrolled rows never show through legibly.

**The Mist Shadow Rule.** Shadows are tinted blue-grey (`rgba(52,78,104,…)`, or `rgba(70,100,127,…)` under the primary button) and diffuse. Never black, never a hard offset.

**The Flat Paper Rule.** Paper surfaces carry no shadow. Only the window, dialog and toast float.

## Shapes

Softly rounded, on a fixed scale. The window and dialogs take 10px. Containers inside the drawer (recording row, transcript, answer, law list), the provider cards and the toast take 8px. Push buttons and the search field take 7px. Source-list items, text inputs, the compose textarea and the citation take 6px. The title plate, the receipt stamp and the drawer tabs (top corners only) take 4px. The keyboard hint takes 3px. Menu-bar items take 5px. The scrollbar thumb is 8px. Circles appear only as status dots: unread (9px), sync (7px), live recording (8px to 9px).

Structure stays classic: 1px Chrome Line borders between regions, a 1px translucent border around the window and dialogs (`rgba(70,90,110,.30)`), and the menu bar's 1px bottom line (`rgba(120,135,150,.28)`).

In dialogs, the title sits on a Chrome Solid plate that interrupts the pinstripes. The pinstripes are 1px lines on a 2px pitch (`rgba(150,166,182,.32)`), in a 12px band starting 8px down, over the glass.

The stamp is the one rotated object (-2deg at rest). The "Não revisado" seal echoes it at -1.5deg and stays square.

### Named Rules
**The Soft Scale Rule.** Corners come from the scale (3, 4, 6, 7, 8, 10px), larger for larger and more outer objects. Nothing is pill-shaped, and circles are reserved for status dots.

## Components

### Menu bar
Classic application menu bar in glass. 26px, Menu Bar Glass with the chrome blur, a 1px translucent bottom line. There is no brand mark: the Windows title bar right above already shows the icon and the name. Flat menu items are 22px tall with 10px side padding. Hover fills the item with Deep Stamp Blue and white text, at a 5px radius. The right side holds the sync status (green dot) and the date and time in numerals.

### Window and title bar
- **Frame:** Chrome Glass with the chrome blur, a 1px translucent border, a 10px radius and the Window float.
- **Title bar:** the native Windows one, light, with the app icon and "Pauta" on the left and the system minimize, maximize and close buttons on the right. It is not drawn by the app, so snap layouts, the system menu and Alt+F4 work as in any other program. Close hides the window to the tray.
- **Dialog title bar:** 28px, transparent over the glass, a 1px Chrome Line below. A centred 600 13px title on the Chrome Solid plate over the pinstripes, and a close button flush with the right edge: full bar height, 40px wide, an X icon, Windows red (`#C42B1C`) with a white X on hover.

**The Windows Controls Rule.** A control that closes, minimizes or maximizes always shows its icon and sits on the right. No empty boxes, nothing on the left.

### App icon
A desk microphone whose head is an @: meetings and e-mail in one sign (the user's own sketch, 2026-12-15). White strokes on a dark navy tile (`#34495E` to `#1B2836`) with a thin lighter edge, so the tile does not vanish on a dark taskbar. This is the one place the navy appears; inside the window the accent stays Stamp Blue. `src-tauri/icons/gerar.py` draws every size. Below 40px the drawing changes: the @ grows and stands straight on its base, without the U-shaped cradle, because both together blur into rings. The title bar, taskbar and tray each get the exact pixel size; Windows never rescales them.

### Buttons
- **Shape:** gently rounded (7px), 28px tall, 12px side padding, 6px icon gap, 16px line icons at 1.5 stroke.
- **Default:** white to Button Face Low gradient, Chrome Edge border, Control raised. Hover turns the face white. Active sinks to Button Pressed with Control pressed. Background and shadow ease over 0.15s. Disabled drops to 55% opacity in Ink 3.
- **Primary:** a Primary Top to Deep Stamp Blue gradient, Deep Stamp Blue border, white text, Primary raised. Hover flattens to Primary Hover and active to Deep Stamp Blue. One primary per screen: "Nova gravação" on the meeting list, "Gravar" in Preparar, "Aprovar ata" in Revisar, "Responder" on the mail toolbar, "Enviar" and "Conectar" in the dialogs.
- **Link:** secondary actions inside paper ("Transcrever de novo", "Cancelar", "Copiar com citação", "Responder por e-mail", "Editar") are plain Deep Stamp Blue text at 12.5px, underlined on hover, with no box.
- **Segmented control:** a 2px-padded well of Chrome Edge at 7px radius; the pressed segment is a white face with a soft raise and weight 600. Used for the meeting steps (Preparar | Gravar | Revisar) and for "Na sala | Chamada neste PC".
- **Danger, armed:** "Excluir" (mail) and "Encerrar" (recording) have red text on the default face. The first click arms it: red fill, red-deep border, white text, label "Confirmar exclusão" / "Confirmar" for 3 seconds. The second click executes.
- **Toolbar order:** primary, secondary actions, separator, danger, then the search field pushed right.

### Search field
280px, 85% white, 7px radius, a Chrome Edge border with Field inset, and a 16px search icon. A "/" key hint sits in a 3px-radius mono chip on Paper Alt. Focus draws a 2px stamp-ink outline 1px out around the whole field.

### Source list (sidebar)
224px, transparent over the window glass, 12px vertical padding, a 1px Chrome Line on the right. Top to bottom: the live row "Gravando 12:04" (red dot, red text, numeral clock; only while recording, grey when paused), the REUNIÕES group (Todas, Perguntas pendentes) and the E-MAIL group (Entrada). Accounts, Enviados, Arquivados, Lixeira and the "Adicionar conta…" link appear indented under Entrada only while the E-mail section is active. Group labels are uppercase 11px; this is the only uppercase in the app outside the stamp and the seal. Items are 28px (accounts 40px, with the address on a second 11px line in Ink 3), with 8px padding and a 6px radius. Hover is 60% white. Selected is a Deep Stamp Blue fill with white text and counts. Counts sit at the right in numerals.

### Mail ledger
The signature list, on opaque paper. A 26px Paper Alt header with Rule column dividers. Sortable headers (Remetente, Hora) show a small filled triangle only when active, and the active header goes to Ink at weight 600. Sticky day-group bars in Paper Alt at 92% with an 8px blur. Rows:
- **Unread dot:** a filled 7px stamp-ink circle, right-aligned in the first column; read rows leave the column empty. There is no protocol number.
- **Content:** account mark, sender, then the subject in Ink with the first line of the body after an em dash in Ink 2. Urgent mail prefixes "Urgente ·" in Docket Red.
- **Time:** right-aligned numerals. A replied mail adds a 13px green reply tick.
- **States:** hover is Ledger Hover (0.12s). Selected is a full Deep Stamp Blue fill with every child in white. A new arrival flashes from Stamp Wash (0.5s). An archived row slides 24px right and fades (0.22s).
- **Keyboard:** arrows or j/k move, "e" archives, "/" focuses search.

### Reading pane with receipt stamp
Opaque white paper with 24px by 32px padding. A head block holds the subject (Headline) and a two-column metadata list (De, Para, Conta, Data), with the stamp to the right, and a rule below. The body text follows as received, with no summary. Attachments are Paper Alt chips with a Rule border and a paper-clip icon. Empty state: "Selecione um e-mail." centred in Ink 3.

**The receipt stamp:** a 1.5px stamp-ink border at a 4px radius, a 2px white gap and a fine inner line in stamp ink at 55%, on Stamp Wash at 55%, rotated -2deg and multiplied over the paper. Uppercase mono reads "Recebido", then the arrival time ("14:27") at 15px, then the date and account. A dashed rule separates "Lido 14:32".

### Meeting ledger
Full width on paper. Sticky groups "Hoje", "Próximas" and "Anteriores" in sentence case. Rows are 36px buttons in five columns: platform mark (40px), client (150 to 200px, weight 600), subject (fluid, Ink 2), one state (170px) and the date and time (120px, mono, right-aligned; only the time under Hoje). The state column shows at most one thing, in this order: "Gravando 12:04" in red with the dot, "Transcrevendo 40%", "2 perguntas" in amber, a check and "Ata aprovada" in green, otherwise nothing. No badges, no uppercase. When recordings are left without a transcription, one Paper Alt strip above the rows says how many and holds the single action that fixes it ("Transcrever todas com o Parakeet", or "Baixar o Parakeet e transcrever"); it is absent in searches and in "Perguntas pendentes". Platform marks follow the Shape-Not-Hue Rule: filled triangle = Google Meet, overlapping squares = Teams, framed lens = Zoom, speech outline = WhatsApp, dot-in-ring = Presencial.

### Meeting screen
Opening a meeting replaces the ledger with one screen. The toolbar holds a chevron back button on the left and the step control in the centre: Preparar | Gravar | Revisar. Future steps are disabled; Gravar carries the red dot while live.
- **Head:** the title at 20px (click to rename) and one metadata line: platform mark, client, platform, date and time in mono. In Revisar the "Gravada" receipt stamp sits on the right (time 15px, date, duration) and strikes once, when the recording ends. An interrupted meeting shows "Interrompida" in the stamp and the reason in red under the metadata.
- **Preparar:** one column up to 640px. Escopo, participants and the client's e-mails as a ruled list. A new recording ("Nova gravação", Ctrl+N) has Assunto and Cliente fields in the head and one strip below a rule: "Onde" (segmented), the microphone in use with a "Trocar…" link, "Som" with a "Testar" link (while it runs, one 6px meter per channel and a plain status: "Com som", "Sem som ainda"), what will happen to the transcription when it is not live (amber only when there will be none, with the download button and "Conferir os créditos de novo"), the LGPD notice as plain text (no checkbox: clicking the primary confirms it), and the primary "Gravar", enabled only after the consent.
- **Gravar:** a strip with the red dot, a 28px mono clock, the state ("Transcrevendo ao vivo", "Pausada", "Só gravando" when there is no live transcription), Pausar/Retomar and the armed Encerrar. Below, two columns: the running transcript with no box (mono time, "Cliente" in Deep Stamp Blue, "Eu" in Ink 3), following the end; and the client's questions, newest first, separated by rules.
- **Revisar:** left, "Transcrição" with the count and engine, the "Transcrever de novo" link, the progress line while a job runs ("Parakeet: 14 de 35 falas · faltam ~18 s", "Cancelar", a 3px meter), a search and the turns. Right, "Perguntas pendentes" and "Ata" (the draft as text, an "Editar" link that opens the autosaving editor, and the primary "Aprovar ata").

### Citation block and "Não revisado" seal
**A question** is not a card: the question in weight 600 with its mono time, the answer as plain text, separated from the next one by a rule. **The citation** under the answer is the only tinted block on the screen: a 1px border in stamp ink at 40% on Stamp Wash, at a 6px radius. The reference line is in mono 11px stamp ink, and the literal excerpt is in typographic quotes, upright. Below sits a row: the seal on the left and the links ("Copiar com citação", "Responder por e-mail") on the right.

**The seal:** uppercase mono 11px in Caution Amber, with a 1.5px amber border, 2px by 6px padding, square, rotated -1.5deg. It reads "Não revisado".

**The refusal:** when there is no source, one Ink 3 line ("Sem resposta com fonte…") in place of the answer, with no seal and no box.

### Dialog
Modal in Dialog Glass with the chrome blur, a 1px translucent border, a 10px radius and the Dialog float, over a misty blurred backdrop. It uses the dialog title bar. The body has 20px by 24px padding with an Ink 2 lead sentence. Dialogs: "Responder" (De line, Para and Assunto fields, a 14px textarea at 6px radius, "Enviar"), "Adicionar conta", "Preferências", "Sobre", the notice dialog (confirmations, alerts, shortcuts), and the Reuniões dialogs "Fila de trabalhos", "Base de normas" (search plus management), "Treinamento", "OpenAI e custos", "Transcrever de novo" and Preferências › "Transcrição". Engine choices are one white list with rules: the recommended engine pre-checked with a "Recomendado" note, unavailable engines disabled with the reason, and the download size on the right. Every dialog closes with "Cancelar" (or "Fechar" when there is no action), and Enter in a one-line field runs the primary button. Provider choice is three white cards at 8px radius with a Chrome Edge border; the checked card gets a stamp-ink border and inset ring on Stamp Wash. Fields are a 96px label column plus a 28px input at 6px radius with Field inset. Errors show in red 12px under the input. The foot is right-aligned, Cancel then primary, over a Chrome Line, with 12px by 24px padding.

### Status bar
26px, transparent over the window glass, a 1px Chrome Line on top, Caption in Ink 2, 14px side padding. Left: the count (meetings, or mails and new mails). Right, only when it applies: per-account sync state (E-mail section), the running job ("Transcrevendo Cliente 40%" with a 56px meter; it opens the Fila de trabalhos), and the demonstration note in Caution Amber.

### Toast
Fixed bottom-centre, 44px from the bottom. Toast Ink fill, white 13px text, 8px by 14px padding, 8px radius, with the Toast shadow. Lasts 2.6s and confirms a sent or connected action in plain words.

### Motion
One easing for everything: `cubic-bezier(.16,1,.3,1)`, an exponential ease-out. Stamp press 0.32s: from 1.35x scale, blurred and transparent, to set. Arrival flash 0.5s. Archive slide 0.22s. Button state 0.15s. Row hover 0.12s. `prefers-reduced-motion` removes every animation and transition.

**The One Strike Rule.** The stamp strikes once: the first time an unread mail is opened, and when a recording ends. Re-opening shows the stamp already set, with no animation.

**The Cited-or-Refused Rule.** Every agent answer carries a citation block and the "Não revisado" seal. Without a source the agent shows the dashed refusal and nothing else.

## Do's and Don'ts

### Do:
- **Do** use stamp ink for every selected, unread, primary, focused or official mark, and for nothing else: `stamp` for marks, outlines and tints, `stamp-deep` for fills under white text.
- **Do** set times, dates and counts as mono numerals with tabular figures. **Don't** invent protocol or sequence numbers for mail or meetings.
- **Do** keep glass on chrome: window body, menu bar, dialog and toast, with `saturate(1.5) blur(28px)`.
- **Do** keep paper panes opaque and flat, and separate their parts with hairline rules (`rule`, `row-rule`).
- **Do** draw structure with 1px lines and give raised controls a 1px white top highlight.
- **Do** take every radius from the scale: 10px window and dialog, 8px containers, 7px buttons and search, 6px items and inputs, 4px tabs and stamp, 3px key hints.
- **Do** tint every shadow blue-grey (`rgba(52,78,104,…)`) and keep it diffuse.
- **Do** isolate destructive actions after a separator and require an armed second click.
- **Do** show every agent answer with a literal citation and the amber "Não revisado" seal, or show the dashed refusal.
- **Do** honour `prefers-reduced-motion` by removing all animation.

### Don't:
- **Don't** use coloured avatars, pill-shaped labels or AI summaries in the ledger. Mail is listed as it arrived.
- **Don't** give accounts their own colours. Use the square, ring and diamond marks in stamp ink.
- **Don't** introduce a second accent hue, or use red, green or amber for anything but state.
- **Don't** put white text on `stamp`; fill with `stamp-deep` instead.
- **Don't** make paper or reading surfaces translucent, or blur what sits behind them.
- **Don't** put shadows inside paper panes or on rows, or use black or hard-offset shadows. Only the window, dialog and toast float.
- **Don't** round anything into a pill, or go past 10px. Circles are reserved for status dots.
- **Don't** enlarge type past the 20px subject line, or add a display face.
- **Don't** repeat the stamp animation on mail that has already been read.


## Sections

Reuniões and E-mail are sections of one window; the app opens in Reuniões. The toolbar, the search, the status bar, the window title and the keyboard shortcuts follow the active section, and actions of the other section are hidden, not disabled. Titles inside paper are sentence case, 13px, weight 600.

- **Menu bar:** Arquivo (Nova gravação Ctrl+N, Novo e-mail…, Adicionar conta…, Sincronizar agora, Preferências… Ctrl+,, Sair), Editar (Buscar, Limpar busca), Reuniões (Todas, Perguntas pendentes, Fila de trabalhos, Base de normas…, Treinamento…, OpenAI e custos…, Excluir esta reunião…), E-mail (Entrada, ordenação), Janela and Ajuda.
- **Reuniões:** the toolbar shows "Nova gravação" (primary) and the search. Opening a meeting switches to the meeting screen; the chevron goes back. Deleting a meeting (menu or Delete) asks for confirmation naming it, because there is no Lixeira for meetings.
- **E-mail:** "Responder" (primary), Encaminhar, Arquivar, Novo, Sincronizar, the armed "Excluir" and the search.
- At 820px and below, a "Reuniões | E-mail" switcher in the toolbar replaces the hidden sidebar.

### Tray panel (painel da bandeja)

The tray panel replaces the old flyout and minibar. It is the one surface with its own look: classic Mac OS (Platinum) with a contemporary finish, approved in `docs/prototipo/painel.html`.
- **Frame:** `#ECECEC` window, 1px dark edge, a 24px title bar with light pinstripes and a minimize button (line icon) at the right that collapses it to the tray. Almost no colour: black ink, greys, the red recording dot.
- **Layout:** status row (dot, mono clock, client, Pausar/Retomar, Encerrar armed), the question cards growing from the bottom (oldest on top), and the conversation under a disclosure triangle (oldest on top, latest at the bottom).
- **Card hierarchy:** who and when in 11px grey; the client's question smaller and grey, in quotes; the answer to give at 14px, weight 500, black, with a 2px dark rule on its left; the source one line in grey, "Copiar" on hover. A 2px line at the base shows the time left; pinned cards lose it.
- **✦ Aprofundar:** opens under the answer, smaller than it, in three short blocks (Por quê, Quem faz o quê, Fontes) with its own scroll (max 180px).
- **Motion:** one easing (`cubic-bezier(.22,1,.36,1)`), short. Waiting is one slow shimmer whose phase follows the clock; text fades in, cards rise in and fade out while collapsing. Nothing moves with reduced motion.
