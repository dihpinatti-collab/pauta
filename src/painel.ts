// Painel da bandeja: junta o que eram o flyout e a barra mínima.
//
// Sem gravação: Cliente, o aviso LGPD (só texto, à vista acima do botão) e Gravar.
// Gravando: relógio, Pausar/Retomar e Encerrar (armado), um cartão por pergunta do cliente,
// em ordem (a mais recente embaixo), e a conversa ao vivo. Cada cartão some no prazo das
// Preferências, a menos que seja fixado; a ✦ aprofunda a resposta (sob demanda, paga).
// Depois: "Reunião salva", com Revisar e Nova gravação.
//
// Tudo o que vem do backend (falas, perguntas, respostas, fontes, nomes) é texto: passa por
// `esc` antes de entrar no HTML.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, type AppPreferences } from "./api";
import {
  citationText,
  formatClock,
  jobIsOpen,
  liveElapsed,
  meetingsApi as mapi,
  onJobs,
  type CreateMeetingInput,
  type Deepening,
  type LiveSnapshot,
  type MeetingQuestion,
  type MeetingTurn,
  type MicrophoneInfo,
  type Readiness,
  type TurnOrigin,
} from "./meetingsApi";

const $ = <T extends HTMLElement>(sel: string) => document.querySelector(sel) as T | null;
const root = document.getElementById("root") as HTMLElement;
const esc = (s: string) =>
  s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
/** A fonte aparece logo abaixo da resposta: no cartão, os marcadores [n] só atrapalham a leitura. */
const plain = (s: string) => s.replace(/\s*\[\d+\]/g, "");
const ic = (id: string) => `<svg class="i" aria-hidden="true"><use href="#${id}"/></svg>`;
const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");

/** Classe de animação que sobrevive a uma nova renderização: continua de onde estava. */
function anim(at: number | undefined, ms: number, cls: string): [string, string] {
  if (!at) return ["", ""];
  const gone = performance.now() - at;
  return gone < ms ? [` ${cls}`, `animation-delay:-${gone}ms;`] : ["", ""];
}

type CardState = "searching" | "answered" | "nosrc";
interface Card {
  /** Id da pergunta; enquanto procura, `busca:<at_iso>`. */
  id: string;
  at_iso: string;
  excerpt: string;
  st: CardState;
  question: MeetingQuestion | null;
  left: number;
  pinned: boolean;
  arriveAt?: number;
  revealAt?: number;
  leaving?: boolean;
  leaveAt?: number;
  copied?: boolean;
  deep?: "loading" | "open" | "closed";
  deepAt?: number;
  deepData?: Deepening;
  deepError?: string;
}
interface Turn {
  origin: TurnOrigin;
  text: string;
  at_iso: string;
  inAt?: number;
}

const EMPTY: LiveSnapshot = { meeting_id: null, paused: false, stopping: false, client: "", started_at: 0, paused_ms: 0 };

const S = {
  snap: EMPTY,
  receivedAt: Date.now(),
  meetingId: null as string | null,
  phase: "idle" as "idle" | "live" | "done",
  cards: [] as Card[],
  turns: [] as Turn[],
  partial: null as { origin: TurnOrigin; text: string } | null,
  /** Prazo dos cartões em ms (0 = nunca somem). */
  ttl: 60_000,
  hover: null as string | null,
  convoOpen: true,
  othersName: "Cliente",
  renaming: false,
  armedUntil: 0,
  alert: "",
  // Sem gravação
  client: "",
  notice: "",
  /** O microfone que a gravação vai usar. */
  mic: null as MicrophoneInfo | null,
  /** O que vai acontecer com a transcrição da próxima gravação. */
  ready: null as Readiness | null,
  starting: false,
  startError: "",
  jobs: "",
  // Depois do fim
  done: null as { meetingId: string; client: string; elapsed: number; questions: number } | null,
  undo: null as { card: Card; index: number } | null,
};

const elapsed = () => liveElapsed(S.snap, S.receivedAt);
const startedAt = () => S.snap.started_at || Date.now();
/** Tempo desde o início da reunião, como na transcrição da janela principal. */
function since(iso: string): string {
  return formatClock(Math.max(0, Date.parse(iso) - startedAt()));
}
const voiceKey = (id: string) => `pauta.voz.${id}`;
function loadVoiceName(id: string): string {
  try {
    return localStorage.getItem(voiceKey(id)) || "Cliente";
  } catch {
    return "Cliente";
  }
}

// ---------- Renderização ----------

function statusHtml(): string {
  const s = S.snap;
  const armed = Date.now() < S.armedUntil;
  const who = s.stopping ? "Encerrando…" : s.paused ? "Pausada" : s.record_only ? "Só gravando" : esc(s.client || "Cliente ainda não reconhecido");
  return `<div class="status"><span class="dot${s.paused ? " off" : ""}" aria-hidden="true"></span>
    <span class="clock" role="timer" id="clock">${formatClock(elapsed())}</span>
    <span class="who">${who}</span>
    <span class="acts">${
      s.paused
        ? `<button class="btn" type="button" data-act="resume">Retomar</button>`
        : `<button class="btn" type="button" data-act="pause"${s.stopping ? " disabled" : ""}>Pausar</button>`
    }<button class="btn${armed ? " armed" : ""}" type="button" data-act="stop"${s.stopping ? " disabled" : ""}>${armed ? "Confirmar" : "Encerrar"}</button></span></div>
    ${S.alert ? `<p class="alert" role="alert">${esc(S.alert)}</p>` : ""}`;
}

function deepHtml(c: Card): string {
  if (c.deep === "loading") {
    return `<div class="deep" role="status" style="--phase:-${(performance.now() % 2200) / 1000}s"><span class="ghost" aria-hidden="true"></span><span class="ghost" aria-hidden="true"></span><span class="ghost short" aria-hidden="true"></span><span class="cite">Aprofundando com a base…</span></div>`;
  }
  if (c.deepError && c.deep === "open") return `<div class="deep"><p class="err">${esc(c.deepError)}</p></div>`;
  if (c.deep !== "open" || !c.deepData) return "";
  const d = c.deepData;
  const [rc, rd] = anim(c.deepAt, 600, "reveal");
  const why = d.why.length ? `<div><h4>Por quê</h4>${d.why.map((w) => `<p>${esc(w)}</p>`).join("")}</div>` : "";
  const who = d.who.length || d.gaps.length
    ? `<div><h4>Quem faz o quê</h4><ul>${d.who.map((a) => `<li><b>${esc(a.agent)}</b>: ${esc(a.action)}</li>`).join("")}</ul>${d.gaps.map((g) => `<p class="gap">Sem fonte na base: ${esc(g)}</p>`).join("")}</div>`
    : "";
  const src = d.sources.length ? `<div><h4>Fontes</h4>${d.sources.map((s) => `<p class="cite">§ ${esc(s.title)}, ${esc(s.locator)}</p>`).join("")}</div>` : "";
  return `<div class="deep${rc}" style="${rd}">${why}${who}${src}</div>`;
}

function cardHtml(c: Card): string {
  let body: string;
  if (c.st === "searching") {
    body = `<div class="seek" role="status" style="--phase:-${(performance.now() % 2200) / 1000}s"><span class="lbl">Procurando a resposta na base…</span><span class="ghost" aria-hidden="true"></span><span class="ghost short" aria-hidden="true"></span></div>`;
  } else if (c.st === "nosrc") {
    const [rc, rd] = anim(c.revealAt, 600, "reveal");
    body = `<p class="wait${rc}" style="${rd}">Sem fonte na base: sem sugestão.</p>`;
  } else {
    const q = c.question!;
    const [rc, rd] = anim(c.revealAt, 600, "reveal");
    const src = q.sources[0];
    body = `<p class="a${rc}" style="${rd}">${esc(plain(q.answer ?? ""))}</p>
      <p class="s"><span>${src ? `§ ${esc(src.title)}, ${esc(src.locator)}${q.sources.length > 1 ? ` +${q.sources.length - 1}` : ""}` : ""}</span><button class="link" type="button" data-copy="${esc(c.id)}">${c.copied ? "Copiada" : "Copiar"}</button></p>${deepHtml(c)}`;
  }
  const spark =
    c.st === "answered"
      ? `<button class="tiny spark${c.deep === "loading" ? " busy" : ""}" type="button" data-deep="${esc(c.id)}" aria-expanded="${c.deep === "open"}" aria-label="${c.deep === "open" ? "Recolher" : "Aprofundar"} a resposta" title="${c.deep === "open" ? "Recolher" : "Aprofundar: por quê, quem faz o quê e fontes"}">${ic("i-spark")}</button>`
      : "";
  const ttl = !c.pinned && S.ttl ? `<span class="ttl" aria-hidden="true"><i data-ttl="${esc(c.id)}" style="width:${Math.max(0, (c.left / S.ttl) * 100)}%"></i></span>` : "";
  const [ac, ad] = c.leaving ? anim(c.leaveAt, 380, "leaving") : anim(c.arriveAt, 450, "arrived");
  return `<article class="card${c.pinned ? " pinned" : ""}${ac}" style="${ad}" data-card="${esc(c.id)}">
    <div class="meta"><b>${esc(S.othersName)}</b><span class="num">${since(c.at_iso)}</span><span class="sp"></span>${spark}
      <button class="tiny" type="button" data-pin="${esc(c.id)}" aria-pressed="${c.pinned}" aria-label="${c.pinned ? "Soltar" : "Fixar"} o cartão" title="${c.pinned ? "Fixado" : "Fixar"}">${ic("i-pin")}</button>
      <button class="tiny" type="button" data-dismiss="${esc(c.id)}" aria-label="Dispensar" title="Dispensar">${ic("i-x")}</button></div>
    <p class="q">“${esc(c.excerpt)}”</p>${body}${ttl}</article>`;
}

function convoHtml(): string {
  const name = (o: TurnOrigin) => (o === "diretor" ? "Eu" : S.othersName);
  const lines = S.turns
    .map((t) => {
      const [tc, td] = anim(t.inAt, 500, "in");
      const who = t.origin === "diretor" ? `<span class="nm me">Eu</span>` : `<button class="nm" type="button" data-act="rename" title="Dar nome a esta voz">${esc(S.othersName)}</button>`;
      return `<div class="turn${tc}" style="${td}"><span class="tm">${since(t.at_iso)}</span>${who}<span class="x">${esc(t.text)}</span></div>`;
    })
    .join("");
  const partial = S.partial
    ? `<div class="turn partial"><span class="tm"></span><span class="nm${S.partial.origin === "diretor" ? " me" : ""}">${esc(name(S.partial.origin))}</span><span class="x">${esc(S.partial.text)}</span></div>`
    : "";
  const rename = S.renaming
    ? `<form class="rename" id="renameForm"><span>Nome de ${esc(S.othersName)}</span><input id="renameIn" placeholder="Ex.: Carlos" aria-label="Nome da voz" maxlength="40"><button class="btn" type="submit">OK</button></form>`
    : "";
  return `<section class="convo${S.convoOpen ? "" : " min"}" aria-label="Conversa">
    <button class="disc" type="button" data-act="convo" aria-expanded="${S.convoOpen}"><svg aria-hidden="true"><use href="#i-tri"/></svg>Conversa</button>
    ${S.convoOpen ? `<div class="tx" id="tx">${lines + partial}</div>${rename}` : ""}</section>`;
}

function emptyText(): string {
  if (S.snap.record_only) return "Só gravando: sem a transcrição ao vivo, as perguntas não aparecem.";
  if (S.snap.paused) return "Pausada: nada é gravado nem enviado.";
  return "As perguntas do cliente aparecem aqui.";
}

function micHtml(): string {
  if (!S.mic) return "";
  return `<p class="notice">Microfone: ${esc(S.mic.in_use ?? "nenhum")}</p>${S.mic.warning ? `<p class="error" role="alert">${esc(S.mic.warning)} A escolha fica em Preferências › Transcrição, na janela do Pauta.</p>` : ""}`;
}

function readyHtml(): string {
  const r = S.ready;
  if (!r?.message) return "";
  return r.outcome === "none"
    ? `<p class="error" role="alert">${esc(r.message)} <button class="link" type="button" data-act="prepare">Resolver no Pauta</button></p>`
    : `<p class="notice">${esc(r.message)}</p>`;
}

/** Redesenha só os trechos do microfone e da checagem, para não tirar o foco de quem digita
 *  o cliente. */
async function loadMic() {
  const [mic, ready] = await Promise.all([mapi.getMicrophoneInfo().catch(() => null), mapi.getReadiness().catch(() => null)]);
  if (JSON.stringify([mic, ready]) === JSON.stringify([S.mic, S.ready])) return;
  S.mic = mic;
  S.ready = ready;
  const el = document.getElementById("mic");
  if (el) el.innerHTML = micHtml() + readyHtml();
}

function render() {
  const keep = (id: string) => {
    const e = document.getElementById(id);
    return e ? { end: e.scrollTop + e.clientHeight >= e.scrollHeight - 6, top: e.scrollTop } : { end: true, top: 0 };
  };
  const tx = keep("tx");
  const list = keep("list");
  const deepTops = new Map<string, number>();
  root.querySelectorAll<HTMLElement>("[data-card]").forEach((el) => {
    const d = el.querySelector<HTMLElement>(".deep");
    if (d) deepTops.set(el.dataset.card!, d.scrollTop);
  });
  const focusedName = (document.activeElement as HTMLElement | null)?.id;

  if (S.phase === "idle") {
    root.innerHTML = `<div class="idle">
      <label class="field">Cliente<input id="clientIn" value="${esc(S.client)}" placeholder="Nome do cliente" maxlength="120"></label>
      <div class="mic" id="mic">${micHtml()}${readyHtml()}</div>
      <p class="notice">Avise os participantes que a reunião será gravada (LGPD). ${esc(S.notice)}</p>
      ${S.startError ? `<p class="error" role="alert">${esc(S.startError)}</p>` : ""}
      <div><button class="btn def" type="button" data-act="start"${S.starting ? " disabled" : ""}>${S.starting ? "Começando…" : "Gravar"}</button></div></div>
      ${S.jobs ? `<div class="jobs"><span>${esc(S.jobs)}</span><span class="sp"></span><button class="link" type="button" data-act="openMain">Abrir o Pauta</button></div>` : ""}`;
  } else if (S.phase === "done" && S.done) {
    const n = S.done.questions;
    root.innerHTML = `<div class="done"><h3>Reunião salva</h3>
      <p>${esc(S.done.client || "Sem cliente")} · <span class="num">${formatClock(S.done.elapsed)}</span></p>
      <p>${n ? `${n} ${n > 1 ? "perguntas foram" : "pergunta foi"} para a revisão.` : "Nenhuma pergunta do cliente."}</p>
      <div class="row"><button class="btn def" type="button" data-act="review">Revisar</button><button class="btn" type="button" data-act="new">Nova gravação</button></div></div>
      ${S.jobs ? `<div class="jobs"><span>${esc(S.jobs)}</span></div>` : ""}`;
  } else {
    root.innerHTML =
      statusHtml() +
      `<div class="list" id="list">${S.cards.length ? S.cards.map(cardHtml).join("") : `<p class="empty">${esc(emptyText())}</p>`}</div>` +
      convoHtml();
  }

  for (const [id, k] of [["tx", tx], ["list", list]] as const) {
    const e = document.getElementById(id);
    if (e) e.scrollTop = k.end ? e.scrollHeight : k.top;
  }
  deepTops.forEach((top, id) => {
    const d = root.querySelector<HTMLElement>(`[data-card="${CSS.escape(id)}"] .deep`);
    if (d) d.scrollTop = top;
  });
  if (S.renaming) $<HTMLInputElement>("#renameIn")?.focus();
  else if (focusedName === "clientIn") {
    const i = $<HTMLInputElement>("#clientIn");
    if (i) {
      i.focus();
      i.setSelectionRange(i.value.length, i.value.length);
    }
  }
}

// ---------- Cartões ----------

function toast(text: string, withUndo = false) {
  const t = document.getElementById("toast")!;
  t.innerHTML = `<span>${esc(text)}</span>${withUndo ? `<button class="link" type="button" data-act="undo">Desfazer</button>` : ""}`;
  t.hidden = false;
  window.clearTimeout((toast as unknown as { h: number }).h);
  (toast as unknown as { h: number }).h = window.setTimeout(() => (t.hidden = true), 5000);
}

function leave(c: Card, after?: (index: number) => void) {
  c.leaving = true;
  c.leaveAt = performance.now();
  window.setTimeout(() => {
    const i = S.cards.indexOf(c);
    if (i >= 0) {
      S.cards.splice(i, 1);
      after?.(i);
      render();
    }
  }, reduceMotion.matches ? 0 : 380);
}

function addSearching(excerpt: string, at_iso: string) {
  if (S.cards.some((c) => c.at_iso === at_iso)) return;
  S.cards.push({ id: `busca:${at_iso}`, at_iso, excerpt, st: "searching", question: null, left: S.ttl, pinned: false, arriveAt: performance.now() });
}

function applyQuestion(q: MeetingQuestion, fresh: boolean) {
  const st: CardState = q.answer && q.sources.length ? "answered" : "nosrc";
  const existing = S.cards.find((c) => c.id === q.id || (c.st === "searching" && c.at_iso === q.at_iso));
  if (existing) {
    Object.assign(existing, { id: q.id, st, question: q, excerpt: q.excerpt, left: S.ttl, revealAt: performance.now() });
    return;
  }
  S.cards.push({ id: q.id, at_iso: q.at_iso, excerpt: q.excerpt, st, question: q, left: S.ttl, pinned: false, arriveAt: fresh ? performance.now() : undefined });
}

async function deepen(c: Card) {
  if (!S.meetingId || !c.question) return;
  if (c.deep === "loading") return;
  if (c.deep === "open") {
    c.deep = "closed";
    return render();
  }
  if (c.deepData) {
    c.deep = "open";
    c.deepAt = performance.now();
    return render();
  }
  // Aberto, o cartão fica fixado: não vence enquanto se lê.
  c.pinned = true;
  c.deep = "loading";
  c.deepError = undefined;
  render();
  try {
    c.deepData = await mapi.deepenQuestion(S.meetingId, c.question.id);
  } catch (e) {
    c.deepError = String((e as { message?: string })?.message ?? e);
  }
  c.deep = "open";
  c.deepAt = performance.now();
  render();
}

// ---------- Estado ao vivo ----------

async function loadMeeting(id: string) {
  const d = await mapi.getMeeting(id).catch(() => null);
  if (!d || S.meetingId !== id) return;
  S.turns = d.turns.map((t: MeetingTurn) => ({ origin: t.origin, text: t.text, at_iso: t.at_iso }));
  for (const q of d.questions) applyQuestion(q, false);
  render();
}

function applySnapshot(s: LiveSnapshot) {
  const prevId = S.meetingId;
  const prevSnap = S.snap;
  S.snap = s;
  S.receivedAt = Date.now();
  if (s.meeting_id && s.meeting_id !== prevId) {
    // Nova gravação (ou o painel abriu no meio de uma).
    Object.assign(S, { meetingId: s.meeting_id, phase: "live", cards: [], turns: [], partial: null, alert: "", done: null, renaming: false, armedUntil: 0 });
    S.othersName = loadVoiceName(s.meeting_id);
    void loadMeeting(s.meeting_id);
  } else if (!s.meeting_id && prevId) {
    S.done = {
      meetingId: prevId,
      client: prevSnap.client,
      elapsed: liveElapsed(prevSnap, S.receivedAt),
      questions: S.cards.filter((c) => c.st !== "searching").length + gone.count,
    };
    Object.assign(S, { meetingId: null, phase: "done", cards: [], turns: [], partial: null, renaming: false });
    gone.count = 0;
  }
  render();
}

/** Cartões que venceram ou foram dispensados nesta reunião (todos seguem na revisão). */
const gone = { count: 0 };

// ---------- Ações ----------

async function startRecording() {
  if (S.starting) return;
  S.client = $<HTMLInputElement>("#clientIn")?.value.trim() ?? S.client;
  S.starting = true;
  S.startError = "";
  render();
  const detected = await mapi.detectCallPlatform().catch(() => null);
  // O aviso fica à vista, acima do botão: clicar em Gravar é a confirmação de que os
  // participantes foram avisados (decisão do usuário: só o texto, sem caixa de marcar).
  const input: CreateMeetingInput = {
    title: "",
    client_name: S.client,
    platform: detected ?? "presencial",
    mode: detected ? "remota" : "presencial",
    scope: "",
    client_key: null,
    participants: [],
    consent_confirmed: true,
    consent_notice_text: S.notice,
  };
  let createdId: string | null = null;
  try {
    const m = await mapi.createMeeting(input);
    createdId = m.id;
    await mapi.startLive(m.id);
    S.client = "";
  } catch (e) {
    // A gravação não começou: a reunião vazia não fica na lista.
    if (createdId) await mapi.deleteMeeting(createdId).catch(() => {});
    S.startError = String((e as { message?: string })?.message ?? e);
  }
  S.starting = false;
  render();
}

function stop() {
  if (Date.now() < S.armedUntil) {
    S.armedUntil = 0;
    render();
    void mapi.stopLive().catch((e) => {
      S.alert = String((e as { message?: string })?.message ?? e);
      render();
    });
    return;
  }
  S.armedUntil = Date.now() + 3000;
  render();
  window.setTimeout(render, 3050);
}

const hide = () => void getCurrentWindow().hide().catch(() => {});

document.addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest("button");
  if (!b) return;
  const find = (id: string | undefined) => S.cards.find((c) => c.id === id);
  if (b.id === "hide") return hide();
  if (b.dataset.dismiss) {
    const c = find(b.dataset.dismiss);
    if (!c || c.leaving) return;
    S.hover = null;
    leave(c, (index) => {
      c.leaving = false;
      S.undo = { card: c, index };
      gone.count++;
    });
    toast("Pergunta dispensada. Continua na revisão da reunião.", true);
    return render();
  }
  if (b.dataset.pin) {
    const c = find(b.dataset.pin);
    if (!c) return;
    c.pinned = !c.pinned;
    c.left = S.ttl;
    return render();
  }
  if (b.dataset.copy) {
    const c = find(b.dataset.copy);
    if (!c?.question) return;
    void navigator.clipboard.writeText(citationText(c.question)).then(
      () => {
        c.copied = true;
        render();
      },
      () => toast("Não foi possível copiar."),
    );
    return;
  }
  if (b.dataset.deep) {
    const c = find(b.dataset.deep);
    if (c) void deepen(c);
    return;
  }
  switch (b.dataset.act) {
    case "start":
      return void startRecording();
    case "pause":
      return void mapi.pauseLive(true).catch(() => {});
    case "resume":
      return void mapi.pauseLive(false).catch(() => {});
    case "stop":
      return stop();
    case "convo":
      S.convoOpen = !S.convoOpen;
      S.renaming = false;
      return render();
    case "rename":
      S.renaming = true;
      return render();
    case "undo":
      if (S.undo) {
        const { card, index } = S.undo;
        card.left = S.ttl;
        card.arriveAt = performance.now();
        S.cards.splice(Math.min(index, S.cards.length), 0, card);
        S.undo = null;
        gone.count = Math.max(0, gone.count - 1);
        document.getElementById("toast")!.hidden = true;
        render();
      }
      return;
    case "review":
      if (S.done) void mapi.openMeetingInMain(S.done.meetingId);
      return hide();
    case "new":
      S.phase = "idle";
      S.done = null;
      return render();
    case "prepare":
      void mapi.openNewRecording(null);
      return hide();
    case "openMain":
      return void mapi.showMainWindow();
  }
});

document.addEventListener("submit", (e) => {
  if ((e.target as HTMLElement).id !== "renameForm") return;
  e.preventDefault();
  const v = $<HTMLInputElement>("#renameIn")?.value.trim();
  if (v && S.meetingId) {
    S.othersName = v;
    try {
      localStorage.setItem(voiceKey(S.meetingId), v);
    } catch {
      /* só conveniência deste computador */
    }
  }
  S.renaming = false;
  render();
});

document.addEventListener("input", (e) => {
  const t = e.target as HTMLInputElement;
  if (t.id === "clientIn") S.client = t.value;
});

document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (S.renaming) {
    S.renaming = false;
    render();
  } else hide();
});

document.addEventListener("mouseover", (e) => {
  const c = (e.target as HTMLElement).closest?.("[data-card]") as HTMLElement | null;
  S.hover = c ? c.dataset.card! : null;
});

// Relógio e prazo dos cartões. Pausada, nada vence.
let last = performance.now();
window.setInterval(() => {
  const now = performance.now();
  const step = now - last;
  last = now;
  if (S.phase !== "live") return;
  const clock = document.getElementById("clock");
  if (clock) clock.textContent = formatClock(elapsed());
  if (!S.ttl || S.snap.paused) return;
  let changed = false;
  for (const c of S.cards.slice()) {
    if (c.pinned || c.leaving || c.st === "searching" || S.hover === c.id) continue;
    c.left -= step;
    if (c.left <= 0) {
      leave(c, () => gone.count++);
      changed = true;
    } else {
      const bar = root.querySelector<HTMLElement>(`[data-ttl="${CSS.escape(c.id)}"]`);
      if (bar) bar.style.width = `${(c.left / S.ttl) * 100}%`;
    }
  }
  if (changed) render();
}, 200);

// ---------- Assinaturas ----------

function applyPrefs(p: AppPreferences) {
  S.ttl = (p.card_ttl_secs ?? 60) * 1000;
  for (const c of S.cards) c.left = S.ttl;
  render();
}

void mapi.onLiveState(applySnapshot);
void mapi.getLiveState().then(applySnapshot);
void mapi.onLive((u) => {
  if (!S.meetingId) return;
  switch (u.kind) {
    case "partial":
      S.partial = { origin: u.origin, text: u.text };
      break;
    case "turn":
      S.turns.push({ origin: u.turn.origin, text: u.turn.text, at_iso: u.turn.at_iso, inAt: performance.now() });
      if (S.partial?.origin === u.turn.origin) S.partial = null;
      break;
    case "searching":
      addSearching(u.excerpt, u.at_iso);
      break;
    case "question":
      applyQuestion(u.question, true);
      break;
    case "error":
    case "no_voice":
      S.alert = u.message;
      break;
    case "reconnected":
      S.alert = "";
      break;
    default:
      return;
  }
  render();
});
void mapi.onConfirmStop(() => {
  if (S.phase === "live" && Date.now() >= S.armedUntil) stop();
});
void api.getPreferences().then(applyPrefs, () => {});
void api.onPrefsChanged(applyPrefs);
void mapi.getLgpdNotice().then((n) => {
  S.notice = n;
  render();
}, () => {});

// Microfone: confere ao abrir o painel e, enquanto ele está em uso, a cada 3 s.
void loadMic();
window.addEventListener("focus", () => void loadMic());
window.setInterval(() => {
  if (S.phase === "idle" && document.hasFocus()) void loadMic();
}, 3000);

// Fila, discreta, só quando há trabalho: "Transcrevendo Cliente 40%".
const clients = new Map<string, string>();
void onJobs(async (jobs) => {
  const open = jobs.filter(jobIsOpen);
  const run = open.find((j) => j.state === "running");
  let text = "";
  if (run) {
    let client = "";
    if (run.meeting_id) {
      if (!clients.has(run.meeting_id)) clients.set(run.meeting_id, await mapi.getMeeting(run.meeting_id).then((d) => d.summary.client_name).catch(() => ""));
      client = clients.get(run.meeting_id) ?? "";
    }
    const what = run.kind === "download_model" ? "Baixando o modelo" : client ? `Transcrevendo ${client}` : "Transcrevendo";
    text = run.total ? `${what} ${Math.round((run.done / run.total) * 100)}%` : `${what}…`;
  } else if (open.length) text = "Trabalhos na fila";
  if (open.length > 1) text += ` · ${open.length} na fila`;
  if (text !== S.jobs) {
    S.jobs = text;
    if (S.phase !== "live") render();
  }
});

render();
