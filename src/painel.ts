// Janelinha: fica no canto da tela, sobre a chamada, e some da captura de tela.
//
// Sem gravação: Cliente, o aviso LGPD (só texto, acima do botão) e Gravar.
// Gravando: relógio, som, Pausar, Encerrar e abrir a página; a última pergunta do cliente com a
// resposta, a última fala e um campo para anotar na página da reunião.
// Depois: continuar gravando, abrir a página ou começar outra.
//
// Tudo o que vem do backend (falas, perguntas, respostas, fontes, nomes) é texto: passa por
// `esc` antes de entrar no HTML.
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  SILENT_MIC,
  citationText,
  formatClock,
  jobIsOpen,
  liveElapsed,
  loudness,
  meetingsApi as mapi,
  note,
  onJobs,
  recordedAt,
  type LiveSnapshot,
  type MeetingQuestion,
  type MicrophoneInfo,
  type Readiness,
  type TurnOrigin,
} from "./meetingsApi";
import { escapeHtml as esc } from "./ui/marks";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const root = $("root");
const ic = (id: string) => `<svg class="i" aria-hidden="true"><use href="#${id}"/></svg>`;
const errText = (e: unknown) => String((e as { message?: string })?.message ?? e);
/** A fonte aparece logo abaixo da resposta: os marcadores [n] só atrapalham a leitura. */
const plain = (s: string) => s.replace(/\s*\[\d+\]/g, "");

/** Troca o HTML só se mudou, para não tirar o foco nem a rolagem. */
const painted = new WeakMap<HTMLElement, string>();
function put(el: HTMLElement, html: string) {
  if (painted.get(el) === html) return;
  painted.set(el, html);
  el.innerHTML = html;
}

let snap: LiveSnapshot = { meeting_id: null, paused: false, stopping: false, client: "", started_at: 0, paused_ms: 0, record_only: false, gaps: [] };
let snapAt = Date.now();
let phase: "idle" | "live" | "done" | "" = "";
let question: { excerpt: string; at_iso: string; found: MeetingQuestion | null } | null = null;
let copied = false;
let line: { origin: TurnOrigin; text: string } | null = null;
let micSilent = false;
let alertText = "";
let notice = "";
let mic: MicrophoneInfo | null = null;
let ready: Readiness | null = null;
let starting = false;
let startError = "";
let jobsText = "";
let done: { id: string; client: string; elapsed: number } | null = null;

const clock = () => formatClock(liveElapsed(snap, snapAt));
const bar = `<button class="btn icon" type="button" data-act="hide" aria-label="Recolher" title="Recolher (Esc)">${ic("i-min")}</button>`;

/** Monta a tela da fase; dentro dela, `paint` só troca os trechos que mudam. */
function show(next: "idle" | "live" | "done") {
  if (phase === next) return paint();
  phase = next;
  root.innerHTML =
    next === "live"
      ? `<header class="mh" id="head"><span class="live" aria-hidden="true"></span><span class="num clock" id="clock" role="timer"></span>
          <span class="lev" id="levMic" title="Seu microfone">${ic("i-mic")}<i></i></span><span class="lev" id="levComputer" title="Som do computador">${ic("i-pc")}<i></i></span>
          <span class="grow"></span><span id="ctl"></span>
          <button class="btn icon" type="button" data-act="page" aria-label="Abrir a página" title="Abrir a página">${ic("i-open")}</button>${bar}</header>
        <div id="warn"></div><div class="mq scroll" id="q" aria-live="polite"></div><p class="last" id="last"></p>
        <form id="noteForm"><input id="noteIn" placeholder="Anotar…" aria-label="Anotar na página da reunião" autocomplete="off" /><button class="btn" type="submit">Enter</button></form>`
      : next === "done"
        ? `<header class="mh"><b>Gravação encerrada</b><span class="grow"></span>${bar}</header><div class="pad" id="done"></div><div id="jobs"></div>`
        : `<header class="mh"><b>Nova gravação</b><span class="grow"></span>${bar}</header>
          <form class="pad" id="recForm"><label class="cli">Cliente<input id="clientIn" placeholder="Nome do cliente" maxlength="120" autocomplete="off" /></label>
            <div id="checks"></div><p class="muted" id="notice"></p><div id="startErr"></div><button class="btn primary" id="recBtn" type="submit"></button></form><div id="jobs"></div>`;
  paint();
}

function paint() {
  if (phase === "live") {
    const off = snap.stopping ? " disabled" : "";
    $("head").classList.toggle("paused", snap.paused);
    $("clock").textContent = clock();
    put(
      $("ctl"),
      `<button class="btn icon" type="button" data-act="pause"${off} aria-label="${snap.paused ? "Retomar" : "Pausar"}" title="${snap.paused ? "Retomar" : "Pausar"}">${ic(snap.paused ? "i-play" : "i-pause")}</button><button class="btn icon danger" type="button" data-act="stop"${off} aria-label="Encerrar" title="Encerrar">${ic("i-stop")}</button>`,
    );
    $("levMic").classList.toggle("off", micSilent);
    put(
      $("warn"),
      alertText
        ? `<p class="fix" role="alert">${esc(alertText)}</p>`
        : micSilent && !snap.paused
          ? `<p class="fix" role="alert">${SILENT_MIC}<button class="btn" type="button" data-act="page">Resolver na página</button></p>`
          : "",
    );
    $("q").hidden = !question;
    put($("q"), questionHtml());
    $("last").textContent = snap.stopping
      ? "Encerrando…"
      : snap.paused
        ? "Pausada: nada está sendo gravado."
        : snap.record_only
          ? "Só gravando. A conversa aparece depois."
          : line
            ? `${line.origin === "diretor" ? "Eu" : "Cliente"}: ${line.text}`
            : "Ouvindo…";
    return;
  }
  put($("jobs"), jobsText ? `<p class="last">${esc(jobsText)}</p>` : "");
  if (phase === "done" && done) {
    put(
      $("done"),
      `<p>${esc(done.client || "Sem cliente")}, <span class="num">${formatClock(done.elapsed)}</span>. Salva neste computador.</p>
       ${startError ? `<p class="fix" role="alert">${esc(startError)}</p>` : ""}
       <div class="acts"><button class="btn primary" type="button" data-act="page">Abrir a página</button><button class="btn" type="button" data-act="resume">Continuar gravando</button><button class="btn" type="button" data-act="new">Nova gravação</button></div>`,
    );
    return;
  }
  const solve = `<button class="btn" type="button" data-act="prepare">Resolver no Pauta</button>`;
  put(
    $("checks"),
    `${mic ? `<p class="muted">Microfone: ${esc(mic.in_use ?? "nenhum")}</p>` : ""}${
      mic?.warning ? `<p class="fix" role="alert">${esc(mic.warning)}${ready?.download ? "" : solve}</p>` : ""
    }${ready?.message ? `<p class="fix">${esc(ready.message)}${ready.download ? solve : ""}</p>` : ""}`,
  );
  $("notice").textContent = `Avise os participantes que a reunião será gravada (LGPD). ${notice}`;
  put($("startErr"), startError ? `<p class="fix" role="alert">${esc(startError)}</p>` : "");
  const rec = $<HTMLButtonElement>("recBtn");
  rec.textContent = starting ? "Começando…" : "Gravar";
  rec.disabled = starting;
}

/** Só a última pergunta: as anteriores estão na página. */
function questionHtml(): string {
  if (!question) return "";
  const q = question.found;
  const t = snap.started_at ? formatClock(recordedAt(Date.parse(question.at_iso), snap.started_at, snap.gaps)) : "";
  const src = q?.sources[0];
  const body = !q
    ? `<p class="muted">Procurando na base de normas…</p>`
    : q.answer && src
      ? `<p>${esc(plain(q.answer))}</p><div class="cite"><b>${esc(src.title)}, ${esc(src.locator)}</b><q>${esc(src.excerpt)}</q></div>
         <div class="act"><button class="btn" type="button" data-act="copy">${copied ? "Copiada" : "Copiar"}</button></div>`
      : `<p class="muted">Sem resposta com fonte. Guardada nas pendentes.</p>`;
  return `<div class="q"><div class="who"><span class="num">${t}</span>Cliente${q?.answer ? `<span class="tag amber">Não revisado</span>` : ""}</div><h3>${esc(question.excerpt)}</h3>${body}</div>`;
}

// ---------- estado ao vivo ----------
async function loadMeeting(id: string) {
  const d = await mapi.getMeeting(id).catch(() => null);
  if (!d || snap.meeting_id !== id) return;
  const q = d.questions.at(-1);
  if (q && !question) question = { excerpt: q.excerpt, at_iso: q.at_iso, found: q };
  const t = d.turns.at(-1);
  if (t && !line) line = { origin: t.origin, text: t.text };
  paint();
}

function applySnapshot(s: LiveSnapshot) {
  const before = snap;
  const beforeAt = snapAt;
  snap = s;
  snapAt = Date.now();
  if (s.meeting_id && s.meeting_id !== before.meeting_id) {
    question = line = null;
    alertText = startError = "";
    micSilent = false;
    void loadMeeting(s.meeting_id);
  } else if (!s.meeting_id && before.meeting_id) {
    done = { id: before.meeting_id, client: before.client, elapsed: liveElapsed(before, beforeAt) };
  }
  show(s.meeting_id ? "live" : done ? "done" : "idle");
}

// ---------- ações ----------
async function startRecording() {
  if (starting) return;
  const client = $<HTMLInputElement>("clientIn").value.trim();
  starting = true;
  startError = "";
  paint();
  const detected = await mapi.detectCallPlatform().catch(() => null);
  let id = "";
  try {
    const m = await mapi.createMeeting({
      title: "", client_name: client, platform: detected ?? "presencial", mode: detected ? "remota" : "presencial", scope: "", client_key: null,
      participants: [], consent_confirmed: false, consent_notice_text: "",
    });
    id = m.id;
    // O aviso fica à vista, acima do botão: clicar em Gravar é a confirmação de que os
    // participantes foram avisados (decisão do usuário: só o texto, sem caixa de marcar).
    await mapi.startLive(id, notice);
  } catch (e) {
    // A gravação não começou: a página vazia não fica na lista.
    if (id) await mapi.deleteMeeting(id).catch(() => {});
    startError = errText(e);
  }
  starting = false;
  paint();
}

const hide = () => void getCurrentWindow().hide().catch(() => {});
const fail = (e: unknown) => {
  if (phase === "live") alertText = errText(e);
  else startError = errText(e);
  paint();
};
const ACTIONS: Record<string, () => unknown> = {
  hide,
  pause: () => mapi.pauseLive(!snap.paused).catch(fail),
  stop: () => mapi.stopLive().catch(fail),
  page: () => {
    const id = snap.meeting_id ?? done?.id;
    if (id) void mapi.openMeetingInMain(id);
    if (!snap.meeting_id) hide();
  },
  resume: () => mapi.startLive(done!.id).catch(fail),
  new: () => {
    done = null;
    startError = "";
    show("idle");
    void loadChecks();
  },
  prepare: () => {
    void mapi.openNewRecording(null);
    hide();
  },
  copy: async () => {
    copied = await navigator.clipboard.writeText(citationText(question!.found!)).then(() => true, () => false);
    paint();
  },
};
document.addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLElement>("[data-act]");
  if (b) void ACTIONS[b.dataset.act!]?.();
});
document.addEventListener("submit", async (e) => {
  e.preventDefault();
  if ((e.target as HTMLElement).id === "recForm") return void startRecording();
  const input = $<HTMLInputElement>("noteIn");
  const text = input.value.trim();
  const id = snap.meeting_id;
  if (!text || !id) return;
  input.value = "";
  try {
    await mapi.addNote(id, note("text", text, snap.paused ? null : new Date().toISOString()));
    input.placeholder = "Anotado na página. Mais alguma coisa?";
    window.setTimeout(() => (input.placeholder = "Anotar…"), 2500);
  } catch (err) {
    // O que foi digitado não se perde.
    input.value = text;
    fail(err);
  }
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") hide();
});
window.setInterval(() => {
  if (phase === "live") $("clock").textContent = clock();
}, 500);

// A janela acompanha a altura do conteúdo, presa ao canto de baixo.
new ResizeObserver(() => void mapi.fitPanel(root.offsetHeight).catch(() => {})).observe(root);

// ---------- assinaturas ----------
void mapi.onLiveState(applySnapshot);
void mapi.getLiveState().then(applySnapshot);
void mapi.onLiveLevel((l) => {
  if (phase !== "live") return;
  $("levMic").style.setProperty("--v", `${loudness(l.mic)}%`);
  $("levComputer").style.setProperty("--v", `${loudness(l.computer ?? 0)}%`);
  $("levComputer").hidden = l.computer === null;
  if (l.mic_silent !== micSilent) {
    micSilent = l.mic_silent;
    paint();
  }
});
void mapi.onLive((u) => {
  if (phase !== "live") return;
  if (u.kind === "partial") line = { origin: u.origin, text: u.text };
  else if (u.kind === "turn") line = { origin: u.turn.origin, text: u.turn.text };
  else if (u.kind === "searching") {
    question = { excerpt: u.excerpt, at_iso: u.at_iso, found: null };
    copied = false;
  } else if (u.kind === "question") {
    question = { excerpt: u.question.excerpt, at_iso: u.question.at_iso, found: u.question };
    copied = false;
  } else if (u.kind === "error" || u.kind === "no_voice") alertText = u.message;
  else if (u.kind === "reconnected") alertText = "";
  else return;
  paint();
});

// Microfone e transcrição: conferidos ao abrir e, com a janelinha em uso, a cada 3 s.
async function loadChecks() {
  [mic, ready, notice] = await Promise.all([
    mapi.getMicrophoneInfo().catch(() => null),
    mapi.getReadiness().catch(() => null),
    mapi.getLgpdNotice().catch(() => notice),
  ]);
  if (phase === "idle") paint();
}
void loadChecks();
window.addEventListener("focus", () => void loadChecks());
window.setInterval(() => {
  if (phase === "idle" && document.hasFocus()) void loadChecks();
}, 3000);

// Fila, discreta, só quando há trabalho: "Transcrevendo Cliente 40%".
const clients = new Map<string, string>();
void onJobs(async (jobs) => {
  const open = jobs.filter(jobIsOpen);
  const run = open.find((j) => j.state === "running");
  let text = open.length ? "Trabalhos na fila" : "";
  if (run) {
    const id = run.meeting_id;
    if (id && !clients.has(id)) clients.set(id, await mapi.getMeeting(id).then((d) => d.summary.client_name).catch(() => ""));
    const what = run.kind === "download_model" ? "Baixando o modelo" : `Transcrevendo ${(id && clients.get(id)) || "a gravação"}`;
    text = run.total ? `${what}, ${Math.round((run.done / run.total) * 100)}%` : `${what}…`;
  }
  if (open.length > 1) text += `. ${open.length} na fila`;
  if (text === jobsText) return;
  jobsText = text;
  if (phase && phase !== "live") paint();
});
