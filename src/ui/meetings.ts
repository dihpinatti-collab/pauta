import {
  SILENT_MIC,
  citationText,
  formatClock,
  isDemo,
  jobIsOpen,
  jobPosition,
  liveElapsed,
  loudness,
  meetingsApi as mapi,
  note,
  onJobs,
  recordedAt,
  titleOf,
  DEFAULT_TITLE,
  type Deepening,
  type EngineId,
  type EngineInfo,
  type Job,
  type LiveSnapshot,
  type LiveUpdate,
  type LocalEngineId,
  type MeetingDetail,
  type MeetingMode,
  type MeetingQuestion,
  type MeetingSummary,
  type MeetingTurn,
  type MicrophoneInfo,
  type PendingRecordings,
  type Platform,
  type Readiness,
  type SoundLevel,
  type TrainingItem,
  type TranscriptionInfo,
} from "../meetingsApi";
import { state } from "../state";
import { escapeHtml as esc } from "./marks";
import { openMenu } from "./menu";
import { createNotes, type NotesEditor } from "./notes";
import { openNoticeDialog } from "./noticeDialog";
import { hideErrorToast, type ToastAction } from "./toast";

export interface MeetingsHooks {
  /** Entrou na seção: limpar a seleção de e-mail e desativar as ações de e-mail. */
  onEnter: () => void;
  /** Saiu da seção para abrir um e-mail ligado. */
  openMail: (messageId: string) => void;
  /** Abre o compositor com rascunho (nunca envia). `onSent` roda só se o diretor enviar. */
  openDraft: (draft: Draft, onSent: () => Promise<void>) => void;
  /** Aviso curto; com `"error"` fica na tela, acima dos modais, até o usuário fechar. */
  toast: (text: string, kind?: "info" | "error", action?: ToastAction) => void;
  /** Erro que precisa de atenção: mesma janela de alerta usada nos e-mails. */
  alert: (title: string, text: string) => void;
  openPrefs: () => void;
}

type Screen = "list" | "meeting";
/** Visões da lista de reuniões. */
type View = "all" | "client" | "pending";

const PNAME: Record<Platform, string> = {
  meet: "Google Meet", teams: "Microsoft Teams", zoom: "Zoom", whatsapp: "WhatsApp", presencial: "Presencial", outra: "Chamada",
};

/** "Onde" na página: o programa da chamada, ou a sala. */
const WHERE: [Platform, string][] = [
  ["teams", "Microsoft Teams, neste PC"], ["meet", "Google Meet, neste PC"], ["zoom", "Zoom, neste PC"],
  ["whatsapp", "WhatsApp, neste PC"], ["outra", "Outra chamada, neste PC"], ["presencial", "Na sala, presencial"],
];

const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => root.querySelector(sel) as T;
const hhmm = (iso: string) => new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
const ddmm = (iso: string) => new Date(iso).toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" });
const dayKey = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
const plural = (n: number, one: string, many = `${one}s`) => (n === 1 ? one : many);
const longDate = (iso: string) => `${new Date(iso).toLocaleDateString("pt-BR", { day: "numeric", month: "long" })}, ${hhmm(iso)}`;
const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
const icon = (id: string) => `<svg class="i" aria-hidden="true"><use href="#${id}"/></svg>`;
const tag = (color: "red" | "amber" | "green" | "blue" | "gray", text: string) => `<span class="tag ${color}">${text}</span>`;
/** A fonte aparece logo abaixo da resposta: os marcadores [n] só atrapalham a leitura. */
const plain = (s: string) => s.replace(/\s*\[\d+\]/g, "");
const isTranscribe = (j: Job) => j.kind === "transcribe_recording" || j.kind === "transcribe_director";
type Draft = { to: string; subject: string; body: string; account_id?: string };

const NOT_LIVE: LiveSnapshot = { meeting_id: null, paused: false, stopping: false, client: "", started_at: 0, paused_ms: 0, record_only: false, gaps: [] };

/** Troca o HTML só se mudou: o foco e a rolagem do que está na tela não se perdem. */
const painted = new WeakMap<HTMLElement, string>();
function put(el: HTMLElement, html: string): boolean {
  if (painted.get(el) === html) return false;
  painted.set(el, html);
  el.innerHTML = html;
  return true;
}

export function setupMeetings(hooks: MeetingsHooks) {
  let active = false;
  let screen: Screen = "list";
  let view: View = "all";
  let search = "";
  let list: MeetingSummary[] = [];
  /** Todas as reuniões, sem a busca: contagens e Recentes. */
  let all: MeetingSummary[] = [];
  /** Fila de trabalhos (transcrição da gravação, download do modelo), sempre atual. */
  let jobs: Job[] = [];
  /** Motores e preferências de transcrição (nomes dos motores na fila e no andamento). */
  let tinfo: TranscriptionInfo | null = null;

  // ---------- estado da página ----------
  /** A página aberta. Página nova: `summary.id` fica vazio até haver o que guardar. */
  let current: MeetingDetail | null = null;
  let editor: NotesEditor | null = null;
  /** Aviso LGPD da próxima gravação. */
  let notice = "";
  /** O usuário escolheu onde é a reunião: a detecção do programa não mexe mais. */
  let whereChosen = false;
  let starting = false;
  /** Na janela estreita o painel fica embaixo da página: só abre a pedido. */
  let peekOpen = innerWidth > 980;
  let tab: "perguntas" | "conversa" = "perguntas";
  /** Perguntas já vistas nesta página: as novas acendem a aba. */
  let seen = 0;
  /** Fala destacada depois de clicar na hora de uma anotação. */
  let hit: string | null = null;
  let txSearch = "";
  const deep = new Map<string, { open: boolean; loading?: boolean; error?: string; data?: Deepening }>();
  /** Reuniões com o pedido da ata copiado: a página espera o rascunho do Claude. */
  const asked = new Map<string, string>();
  let editingMinutes = false;
  /** Texto da ata ainda não salvo, por reunião: sobrevive a troca de etapa e a redesenhos. */
  const minutesDraft = new Map<string, string>();
  const autosaveTimers = new Map<string, number>();
  /** Reunião de onde o diretor pulou para um e-mail: permite voltar a ela. */
  let returnTo: { meetingId: string; title: string; mailId: string } | null = null;
  const showErr = (e: unknown) => hooks.alert("Não foi possível concluir", errText(e));

  // ---------- estado ao vivo ----------
  let snap: LiveSnapshot = NOT_LIVE;
  let snapAt = Date.now();
  let livePartial: { origin: string; text: string } | null = null;
  /** Perguntas com a resposta ainda sendo buscada. */
  let searching: { excerpt: string; at_iso: string }[] = [];
  let micSilent = false;
  /** "Continuar gravando" clicado enquanto a gravação ainda encerrava. */
  let resumeId: string | null = null;
  let budgetWarned = false;
  const isLive = (id?: string) => Boolean(snap.meeting_id) && (id === undefined || snap.meeting_id === id);
  const liveHere = () => Boolean(current?.summary.id) && isLive(current!.summary.id);
  const liveClock = () => formatClock(liveElapsed(snap, snapAt));

  const bodyEl = $("#body");
  const viewEl = $("#meetView");
  const peekEl = $("#peek");
  const streamEl = $("#stream");
  const dockEl = $("#dockWrap");

  const engineName = (id: string | null | undefined) =>
    tinfo?.engines.find((e) => e.id === id)?.name ?? (id === "openai" ? "OpenAI" : "Transcrição");
  const loadTinfo = async () => {
    tinfo = await mapi.getTranscriptionInfo().catch(() => tinfo);
    return tinfo;
  };
  /** O motor de um trabalho. No download do Whisper o parâmetro é o tamanho do modelo. */
  const jobEngine = (j: Job) => (j.kind === "download_model" && j.arg !== "parakeet" ? "whisper_cpu" : j.arg);
  const openDownload = (engine?: string) =>
    jobs.find((j) => j.kind === "download_model" && jobIsOpen(j) && (!engine || jobEngine(j) === engine)) ?? null;

  /** Pede o consentimento, escolhe o motor e põe o download na fila. `false` = não baixou. */
  async function offerDownload(e: { id: LocalEngineId; name: string; approx_mb: number }, then = ""): Promise<boolean> {
    const ok = await openNoticeDialog({
      title: "Baixar o motor de transcrição",
      lead: `O Pauta vai baixar o ${e.name} (cerca de ${e.approx_mb} MB) do Hugging Face, onde o modelo é publicado. Depois disso a transcrição local funciona sem internet.${then}`,
      details: [],
      safeLabel: "Agora não",
      actionLabel: "Baixar",
    });
    if (!ok) return false;
    const st = (await loadTinfo())?.settings;
    if (st && st.local_engine !== e.id) tinfo = await mapi.setTranscriptionSettings({ ...st, local_engine: e.id });
    await mapi.downloadLocalModel(e.id);
    return true;
  }

  // ---------- checagem antes de gravar ----------
  /** O que vai acontecer com a transcrição da próxima gravação. */
  let ready: Readiness | null = null;
  let checkedCreditsAt = 0;
  let checkingCredits = false;
  const downloadingHtml = (job: Job) =>
    `<span>Baixando o ${esc(engineName(jobEngine(job)))}: <span class="num">${pctOf(job)}%</span></span>`;
  const paintReady = () => paintTop();
  async function loadReady() {
    ready = await mapi.getReadiness().catch(() => ready);
    paintReady();
  }
  /** A OpenAI só diz que os créditos acabaram quando se usa: confere antes da reunião, no
   *  máximo a cada 10 min, ou já, quando o usuário pede. */
  async function checkCredits(now = false) {
    if (checkingCredits || (!now && Date.now() - checkedCreditsAt < 600_000)) return;
    checkingCredits = true;
    checkedCreditsAt = Date.now();
    paintReady();
    const before = ready?.no_credits;
    try {
      ready = await mapi.checkCredits();
      if (now) hooks.toast(ready.no_credits ? "A conta da OpenAI continua sem créditos." : "Créditos conferidos.");
      if (before !== ready.no_credits) void loadPending();
    } catch (e) {
      if (now) hooks.toast(`Não foi possível conferir os créditos: ${errText(e)}`, "error");
    }
    checkingCredits = false;
    paintReady();
  }
  document.addEventListener("click", (e) => {
    const what = (e.target as HTMLElement).closest?.<HTMLElement>("[data-ready]")?.dataset.ready;
    if (what === "credits") void checkCredits(true);
    if (what === "download" && ready?.download) {
      const { engine, name, approx_mb } = ready.download;
      offerDownload({ id: engine, name, approx_mb }).catch((err) => hooks.toast(`Não foi possível baixar: ${errText(err)}`, "error"));
    }
  });

  // ---------- teste de som ----------
  /** Nível de agora e se cada canal já captou algum som neste teste. */
  let sound: { on: boolean; level: SoundLevel; mic: boolean; computer: boolean } | null = null;
  const channelHtml = (id: "mic" | "computer", name: string, silent: string) => {
    const s = sound!;
    const state = s[id]
      ? `<span class="ok-line">${icon("i-check")}Com som</span>`
      : `<span class="${s.on ? "muted" : "warn-line"}">${s.on ? "Sem som ainda" : silent}</span>`;
    return `<div class="level"><span>${name}</span><span class="meter"><i data-level="${id}"></i></span>${state}</div>`;
  };
  const soundHtml = () =>
    sound
      ? `<div class="levels" role="status">${channelHtml("mic", "Microfone", "Sem som. Fale mais perto ou troque o microfone.")}${
          sound.level.computer === null ? "" : channelHtml("computer", "Computador", "Sem som. Confira a saída de áudio do Windows.")
        }${sound.on ? `<p class="muted">${sound.level.computer === null ? "Fale algo." : "Fale algo e toque um som no computador."}</p>` : ""}</div>`
      : "";
  async function startSound() {
    const remote = current?.summary.platform !== "presencial";
    sound = { on: true, level: { mic: 0, computer: remote ? 0 : null, done: false }, mic: false, computer: false };
    paintTop();
    try {
      await mapi.startSoundTest(remote ? "remota" : "presencial");
    } catch (e) {
      dropSound();
      hooks.toast(`Não foi possível testar o som: ${errText(e)}`, "error");
    }
  }
  /** Sair da página, trocar o lugar da reunião ou o microfone encerra o teste. */
  function dropSound() {
    if (sound?.on) void mapi.stopSoundTest().catch(() => {});
    sound = null;
    paintTop();
  }
  void mapi.onSoundLevel((l) => {
    if (!sound?.on) return;
    if (!document.getElementById("startBox")) return dropSound();
    sound.level = l;
    sound.mic ||= l.mic > 0;
    sound.computer ||= (l.computer ?? 0) > 0;
    sound.on = !l.done;
    paintTop();
    for (const id of ["mic", "computer"] as const) {
      const bar = document.querySelector<HTMLElement>(`#startBox [data-level="${id}"]`);
      if (bar) bar.style.width = `${loudness(l[id] ?? 0)}%`;
    }
  });
  document.addEventListener("click", (e) => {
    const what = (e.target as HTMLElement).closest?.<HTMLElement>("[data-sound]")?.dataset.sound;
    if (what === "start") void startSound();
    if (what === "stop") void mapi.stopSoundTest().catch(() => {});
  });

  // ---------- gravações sem transcrição ----------
  let pending: PendingRecordings | null = null;
  const pendingHtml = () => {
    const n = pending?.items.length ?? 0;
    if (!n || search) return "";
    const job = openDownload();
    const eng = pending!.engine;
    const act = eng
      ? `<button class="btn" type="button" data-pending="run">${n > 1 ? "Transcrever todas" : "Transcrever"} ${eng === "openai" ? "pela OpenAI" : `com o ${esc(engineName(eng).split(" ")[0])}`}</button>`
      : job
        ? downloadingHtml(job)
        : ready?.download
          ? `<button class="btn" type="button" data-pending="download">Baixar o ${esc(ready.download.name)} e transcrever</button>`
          : "";
    return `<div class="pend-bar"><span><b class="num">${n}</b> ${n > 1 ? "gravações ficaram" : "gravação ficou"} sem transcrição.</span><span class="grow"></span>${act}</div>`;
  };
  function paintPending() {
    const el = document.getElementById("pendBar");
    if (el) el.innerHTML = pendingHtml();
  }
  async function loadPending() {
    const [p, r] = await Promise.all([mapi.getPendingRecordings().catch(() => null), mapi.getReadiness().catch(() => null)]);
    pending = p;
    ready = r ?? ready;
    paintPending();
    paintReady();
  }
  async function runPending(what: string) {
    if (!pending?.items.length) return;
    const { items, billed } = pending;
    const n = items.length;
    try {
      if (what === "download") {
        if (!ready?.download) return;
        const { engine, name, approx_mb } = ready.download;
        // A fila roda em ordem: as transcrições esperam o download terminar.
        if (!(await offerDownload({ id: engine, name, approx_mb }, ` Em seguida ${n > 1 ? `as ${n} gravações são transcritas` : "a gravação é transcrita"}.`))) return;
        for (const i of items) await mapi.transcribeRecording(i.meeting_id, engine);
      } else {
        const ok =
          !billed ||
          (await openNoticeDialog({
            title: "Transcrever pela OpenAI",
            lead: `O áudio de ${n} ${plural(n, "gravação", "gravações")} vai para a OpenAI, que cobra por minuto. O gasto entra no teto do mês.`,
            details: [],
            safeLabel: "Cancelar",
            actionLabel: "Transcrever",
          }));
        if (!ok) return;
        await mapi.transcribePending();
      }
      hooks.toast(`${n} ${plural(n, "gravação", "gravações")} na fila de transcrição.`);
    } catch (e) {
      hooks.toast(`Não foi possível pôr as gravações na fila: ${errText(e)}`, "error");
    }
    void loadPending();
  }
  document.addEventListener("click", (e) => {
    const what = (e.target as HTMLElement).closest?.<HTMLElement>("[data-pending]")?.dataset.pending;
    if (what) void runPending(what);
  });

  // ---------- microfone ----------
  /** O microfone que a gravação vai usar, com o aviso quando ele não serve. */
  let mic: MicrophoneInfo | null = null;
  const micPrefHtml = () => {
    if (!mic) return `<p class="muted">Não foi possível listar os microfones.</p>`;
    const lost = mic.chosen && !mic.chosen_connected ? mic.chosen : null;
    const opts = mic.devices.map((d) => `<option value="${esc(d.id ?? "")}"${(mic!.chosen?.id ?? null) === d.id ? " selected" : ""}>${esc(d.name)}</option>`);
    if (lost) opts.push(`<option value="${esc(lost.id)}" selected disabled>${esc(lost.name)} (desconectado)</option>`);
    return `<select id="micSel" aria-label="Microfone">${opts.join("")}</select>${mic.warning ? `<p class="warn-line" role="alert">${esc(mic.warning)}</p>` : ""}`;
  };
  /** Redesenha só os trechos do microfone: o que está sendo digitado na tela não se perde. */
  function paintMic() {
    paintTop();
    const pref = document.getElementById("micPref");
    if (pref) {
      const focused = document.activeElement?.id === "micSel";
      pref.innerHTML = micPrefHtml();
      if (focused) document.getElementById("micSel")?.focus();
    }
  }
  async function loadMic() {
    const next = await mapi.getMicrophoneInfo().catch(() => null);
    if (JSON.stringify(next) === JSON.stringify(mic)) return;
    mic = next;
    paintMic();
  }
  document.addEventListener("click", (e) => {
    if ((e.target as HTMLElement).closest?.("[data-mic-change]")) void openTranscription();
  });
  document.addEventListener("change", async (e) => {
    const sel = e.target as HTMLSelectElement;
    if (sel.id !== "micSel") return;
    try {
      mic = await mapi.chooseMicrophone(sel.value || null);
      dropSound();
      hooks.toast("Microfone trocado.");
    } catch (err) {
      hooks.toast(errText(err), "error");
      mic = await mapi.getMicrophoneInfo().catch(() => mic);
    }
    paintMic();
  });
  // Conectar ou tirar um headset aparece sozinho enquanto o microfone está à vista.
  window.setInterval(() => {
    if (!document.hasFocus()) return;
    const box = document.getElementById("startBox");
    if (box || document.querySelector("dialog[open] #micPref")) void loadMic();
    if (box && !whereChosen) void detectWhere();
  }, 3000);

  // ---------- modo e cromo ----------
  type Mode = "mail" | "meetings" | "meeting";
  const mode = (): Mode => (!active ? "mail" : screen === "meeting" ? "meeting" : "meetings");
  const pageTitle = () => (current && titleOf(current.summary)) || "Sem título";

  /** Troca tudo o que é da seção: barra do topo, busca, painel da direita e títulos. */
  function applyChrome() {
    const m = mode();
    for (const x of ["mail", "meetings", "meeting"]) bodyEl.classList.toggle(`mode-${x}`, m === x);
    document.querySelectorAll<HTMLElement>("[data-view]").forEach((el) => (el.hidden = !el.dataset.view!.split(" ").includes(m)));
    const q = $<HTMLInputElement>("#q");
    q.placeholder = m === "mail" ? "Buscar nos e-mails" : "Buscar nas reuniões";
    q.setAttribute("aria-label", q.placeholder);
    if (document.activeElement !== q) q.value = m === "mail" ? state.search : search;
    document.querySelectorAll<HTMLButtonElement>("[data-meetings]").forEach((b) => {
      if (m === "meetings" && b.dataset.meetings === (view === "pending" ? "pending" : "all")) b.setAttribute("aria-current", "true");
      else b.removeAttribute("aria-current");
    });
    $("#crumbHome").hidden = m !== "meeting";
    if (m !== "mail") $("#winTitle").textContent = m === "meeting" ? pageTitle() : "Reuniões";
    document.title = `Pauta — ${$("#winTitle").textContent}`;
    paintRecents();
    paintPeek();
    paintDock();
  }

  function paintRecents() {
    const open = mode() === "meeting" ? current?.summary.id : "";
    put(
      $("#recents"),
      all
        .slice(0, 6)
        .map((m) => `<li><button type="button" data-act="open" data-mid="${esc(m.id)}"${m.id === open ? ' aria-current="true"' : ""}>${icon("i-page")}<span class="label">${esc((m.id === open && titleOf(current!.summary)) || titleOf(m) || m.client_name || "Sem título")}</span></button></li>`)
        .join(""),
    );
    $("#recentsHead").hidden = !all.length;
  }

  async function enter(f: "all" | "pending") {
    await leavePage();
    active = true;
    screen = "list";
    view = f;
    state.view = "meetings";
    hooks.onEnter();
    applyChrome();
    renderList();
    await refresh();
  }

  function leave() {
    if (!active) return;
    void leavePage();
    active = false;
    state.view = "mail";
    applyChrome();
  }

  /** Antes de sair da página: guarda o que falta e para o teste de som. */
  async function leavePage() {
    dropSound();
    const saving = flushPage();
    current = null;
    editor = null;
    await saving;
  }

  // ---------- lista ----------
  async function refresh() {
    try {
      list = await mapi.listMeetings(search, false);
    } catch (e) {
      list = [];
      showErr(e);
    }
    await updateCounts(search ? undefined : list);
    if (mode() === "meetings") renderList();
    if (active) void loadPending();
  }

  async function updateCounts(known?: MeetingSummary[]) {
    all = known ?? (await mapi.listMeetings("", false).catch(() => all));
    const pend = all.reduce((n, m) => n + m.pending_questions, 0);
    $("#meetPendCount").textContent = pend ? String(pend) : "";
    paintRecents();
  }

  const untranscribed = (m: MeetingSummary) => m.recorded && Boolean(m.ended_at) && !m.turns_count && !isLive(m.id);
  /** Uma situação só, a mais importante. */
  function situation(m: MeetingSummary, took = ""): string {
    if (isLive(m.id)) {
      if (snap.stopping) return tag("gray", "Encerrando");
      return tag(snap.paused ? "amber" : "red", snap.paused ? "Pausada" : "Gravando");
    }
    if (!m.recorded) return tag("gray", "Não gravada");
    const j = jobs.find((x) => x.meeting_id === m.id && isTranscribe(x) && jobIsOpen(x));
    if (j) return tag("blue", j.state === "queued" ? "Na fila para transcrever" : `Transcrevendo <span class="num">&nbsp;${pctOf(j)}%</span>`);
    if (m.minutes_approved) return tag("green", "Ata aprovada");
    if (untranscribed(m)) return tag("blue", "Sem transcrição");
    return tag("gray", `Gravada${took ? `, ${took}` : ""}`);
  }

  function whenOf(iso: string): string {
    const k = dayKey(new Date(iso));
    const today = dayKey(new Date());
    if (k === today) return `Hoje, ${hhmm(iso)}`;
    if (k === dayKey(new Date(Date.now() - 86_400_000))) return `Ontem, ${hhmm(iso)}`;
    const other = new Date(iso).getFullYear() !== new Date().getFullYear();
    return new Date(iso).toLocaleDateString("pt-BR", { day: "numeric", month: "short", ...(other ? { year: "numeric" } : {}) });
  }

  function renderList() {
    const row = (m: MeetingSummary) =>
      `<tr tabindex="0" data-act="open" data-mid="${esc(m.id)}"><td>${esc(titleOf(m) || "Sem título")}</td><td>${esc(m.client_name || "")}</td><td class="muted">${whenOf(m.started_at)}</td><td>${situation(m)}</td><td class="num">${m.pending_questions || ""}</td></tr>`;
    const shown = view === "pending" ? list.filter((m) => m.pending_questions > 0 || untranscribed(m)) : list;
    let rows: string;
    if (view === "client") {
      const names = [...new Set(shown.map((m) => m.client_name))].sort((a, b) => (a ? (b ? a.localeCompare(b, "pt-BR") : -1) : 1));
      rows = names
        .map((c) => `<tr class="g"><td colspan="5">${esc(c || "Sem cliente")}</td></tr>${shown.filter((m) => m.client_name === c).map(row).join("")}`)
        .join("");
    } else rows = shown.map(row).join("");
    const views: [View, string][] = [["all", "Todas"], ["client", "Por cliente"], ["pending", "Com pendência"]];
    const empty = search
      ? `<p class="empty-line">Nada para “${esc(search)}”. <button class="link" type="button" data-act="clear-search">Limpar a busca</button></p>`
      : `<p class="empty-line">${view === "pending" ? "Nada pendente." : "Nenhuma reunião ainda. Comece por Nova reunião."}</p>`;
    const changed = put(
      viewEl,
      `<div class="wide"><div class="head"><h1 class="title">Reuniões</h1><button class="btn primary" type="button" data-act="new">${icon("i-plus")}Nova reunião</button></div>
        <div id="pendBar"></div>
        <div class="views" role="tablist">${views.map(([v, t]) => `<button type="button" role="tab" data-act="view" data-v="${v}" aria-selected="${view === v}">${t}</button>`).join("")}</div>
        ${rows ? `<table class="meets"><thead><tr><th>Assunto</th><th>Cliente</th><th>Quando</th><th>Situação</th><th>Perguntas</th></tr></thead><tbody>${rows}</tbody></table>` : empty}</div>`,
    );
    if (changed) paintPending();
  }

  /** Teclado (j/k, setas): anda o foco pelas linhas da lista. */
  function move(delta: number) {
    if (mode() !== "meetings") return;
    const rows = [...viewEl.querySelectorAll<HTMLElement>("tr[data-mid]")];
    if (!rows.length) return;
    const i = rows.indexOf(document.activeElement as HTMLElement);
    const next = i === -1 ? (delta > 0 ? 0 : rows.length - 1) : Math.max(0, Math.min(rows.length - 1, i + delta));
    rows[next].focus();
    rows[next].scrollIntoView({ block: "nearest" });
  }

  function clearSearch() {
    if (!search) return;
    search = "";
    $<HTMLInputElement>("#q").value = "";
    if (mode() === "meetings") void refresh();
  }

  // ---------- página: abrir, guardar e sair ----------
  function showPage(d: MeetingDetail) {
    active = true;
    state.view = "meetings";
    hooks.onEnter();
    current = d;
    screen = "meeting";
    txSearch = "";
    hit = null;
    editingMinutes = false;
    whereChosen = Boolean(d.summary.id);
    seen = d.questions.length;
    tab = "perguntas";
    searching = liveHere() ? searching : [];
    mountPage();
    applyChrome();
    viewEl.scrollTop = 0;
    if (!d.summary.recorded) {
      void loadStart();
    }
  }

  async function openMeeting(id: string) {
    // A página aberta é guardada antes de ser lida de novo.
    await flushPage();
    let d: MeetingDetail;
    try {
      d = await mapi.getMeeting(id);
    } catch (e) {
      showErr(e);
      return;
    }
    if (current?.summary.id !== id) dropSound();
    showPage(d);
  }

  /** Página nova. Só vai para o banco quando há o que guardar, ou ao gravar. */
  async function openNewMeeting(preset?: MeetingMode) {
    await leavePage();
    const now = new Date().toISOString();
    showPage({
      summary: {
        id: "", title: DEFAULT_TITLE, client_name: "", platform: preset === "remota" ? "outra" : "presencial", mode: preset ?? "presencial",
        started_at: now, ended_at: null, scope: "", cost_usd: 0, client_key: null, expires_at: now, pending_questions: 0, total_questions: 0,
        turns_count: 0, end_reason: null, minutes_approved: false, recorded: false,
      },
      participants: [], consent: null, turns: [], questions: [], minutes: null, related_emails: [], notes: [], gaps: [],
    });
    whereChosen = preset === "presencial";
    $("#title", viewEl).focus();
    if (!whereChosen) void detectWhere();
  }

  /** O que a faixa de começar mostra: microfone, transcrição e o aviso aos participantes. */
  async function loadStart() {
    notice = await mapi.getLgpdNotice().catch(() => notice);
    await Promise.all([loadTinfo(), loadMic(), loadReady()]);
    // Sem esperar: a página já abriu com o que se sabia.
    if (ready?.engine === "openai" || ready?.no_credits) void checkCredits();
  }

  async function detectWhere() {
    const d = current;
    const p = await mapi.detectCallPlatform().catch(() => null);
    if (!p || whereChosen || d !== current || !d || d.summary.platform === p) return;
    setWhere(p);
  }
  function setWhere(p: Platform) {
    const m = current!.summary;
    m.platform = p;
    m.mode = p === "presencial" ? "presencial" : "remota";
    const sel = document.getElementById("where") as HTMLSelectElement | null;
    if (sel) sel.value = p;
    dropSound();
    if (m.id) later("where", async () => void (await mapi.updateMeetingInfo(m.id, null, p)));
  }

  /** O que ainda não foi guardado, por campo. */
  const waiting = new Map<string, { timer: number; run: () => Promise<void> }>();
  function later(key: string, run: () => Promise<void>, ms = 600) {
    window.clearTimeout(waiting.get(key)?.timer);
    waiting.set(key, { run, timer: window.setTimeout(() => void runSave(key), ms) });
  }
  async function runSave(key: string) {
    const w = waiting.get(key);
    if (!w) return;
    window.clearTimeout(w.timer);
    waiting.delete(key);
    try {
      await w.run();
    } catch (e) {
      hooks.toast(`Não foi possível salvar a página: ${errText(e)}`, "error");
    }
  }
  async function flushPage() {
    await Promise.all([...waiting.keys()].map(runSave));
  }

  const creating = new WeakMap<MeetingDetail, Promise<string>>();
  /** Garante a página no banco e devolve o id. */
  function ensureSaved(d: MeetingDetail): Promise<string> {
    const m = d.summary;
    if (m.id) return Promise.resolve(m.id);
    let p = creating.get(d);
    if (!p) {
      p = mapi
        .createMeeting({
          title: titleOf(m), client_name: m.client_name, platform: m.platform, mode: m.mode, scope: "", client_key: null, participants: [],
          consent_confirmed: false, consent_notice_text: "",
        })
        .then((s) => {
          m.id = s.id;
          m.started_at = s.started_at;
          void updateCounts();
          return s.id;
        });
      p.catch(() => creating.delete(d));
      creating.set(d, p);
    }
    return p;
  }

  async function reloadCurrent() {
    const id = current?.summary.id;
    if (!id) return;
    await flushPage();
    const d = await mapi.getMeeting(id).catch(() => null);
    if (!d || current?.summary.id !== id) return;
    current = d;
    const t = document.getElementById("title");
    if (t && document.activeElement !== t) t.textContent = titleOf(d.summary);
    const c = document.getElementById("client") as HTMLInputElement | null;
    if (c && document.activeElement !== c) c.value = d.summary.client_name;
    paintPage();
    applyChrome();
  }

  function backToList() {
    void enter(view === "pending" ? "pending" : "all").then(() => viewEl.scrollTo(0, 0));
  }

  // ---------- página: desenho ----------
  const gaps = () => (liveHere() ? snap.gaps : current!.gaps);
  /** Tempo da gravação em que algo aconteceu; vazio fora dela. */
  function recTime(iso: string): string {
    const m = current?.summary;
    if (!m?.recorded || Date.parse(iso) < Date.parse(m.started_at)) return "";
    return formatClock(recordedAt(Date.parse(iso), Date.parse(m.started_at), gaps()));
  }

  function mountPage() {
    const d = current!;
    const m = d.summary;
    const prop = (ic: string, name: string, value: string) => `<dt>${icon(ic)}${name}</dt><dd>${value}</dd>`;
    const people = d.participants.map((p) => p.name).filter(Boolean).join(", ");
    painted.delete(viewEl);
    viewEl.innerHTML = `<article class="sheet">
      <h1 class="title" id="title" contenteditable="plaintext-only" spellcheck="false" data-ph="Sem título" role="textbox" aria-label="Assunto da reunião"></h1>
      <dl class="props">
        ${prop("i-user", "Cliente", `<input id="client" placeholder="Vazio" aria-label="Cliente" autocomplete="off" />`)}
        ${prop("i-cam", "Onde", `<select id="where" aria-label="Onde é a reunião">${WHERE.map(([p, t]) => `<option value="${p}">${t}</option>`).join("")}</select>`)}
        ${prop("i-cal", "Quando", `<span id="when"></span>`)}
        ${people ? prop("i-user", "Participantes", `<span>${esc(people)}</span>`) : ""}
        ${m.scope ? prop("i-page", "Escopo", `<span>${esc(m.scope)}</span>`) : ""}
        ${prop("i-clock", "Situação", `<span id="situation"></span>`)}
      </dl>
      <div id="ctxSec" class="ctx" hidden></div>
      <hr class="rule" />
      <section id="topSec"></section>
      <div id="notes" class="notes" aria-label="Anotações"></div>
      ${
        d.related_emails.length
          ? `<section class="mails"><h2 class="sect">E-mails do cliente</h2><ul class="lines">${d.related_emails
              .map((e) => `<li><button type="button" class="line-btn" data-act="mail" data-id="${esc(e.id)}"><span>${esc(e.subject)}<small>${esc(e.from_name || e.from_email)}</small></span><span class="num">${ddmm(e.date_iso)}</span></button></li>`)
              .join("")}</ul></section>`
          : ""
      }</article>`;

    const title = $("#title", viewEl);
    title.textContent = titleOf(m);
    title.oninput = () => {
      if (!title.textContent) title.replaceChildren();
      const text = (title.textContent ?? "").replace(/\s+/g, " ").trim();
      current!.summary.title = text || DEFAULT_TITLE;
      $("#winTitle").textContent = pageTitle();
      document.title = `Pauta — ${pageTitle()}`;
      paintRecents();
      later("title", async () => {
        await mapi.updateMeetingInfo(await ensureSaved(d), text || DEFAULT_TITLE, null);
        await updateCounts();
      });
    };
    title.onkeydown = (e) => {
      if (e.key !== "Enter") return;
      e.preventDefault();
      editor?.focusEnd();
    };
    const client = $<HTMLInputElement>("#client", viewEl);
    client.value = m.client_name;
    client.oninput = () => {
      current!.summary.client_name = client.value.trim();
      later("client", async () => {
        await mapi.setMeetingClient(await ensureSaved(d), client.value.trim(), null);
        await updateCounts();
      });
    };
    const where = $<HTMLSelectElement>("#where", viewEl);
    where.value = m.platform;
    where.disabled = m.recorded;
    where.onchange = () => {
      whereChosen = true;
      setWhere(where.value as Platform);
    };

    editor = createNotes($("#notes", viewEl), {
      now: () => (liveHere() && !snap.paused && !snap.stopping ? new Date().toISOString() : null),
      clock: (iso) => recTime(iso),
      onJump: jump,
      onChange: () => saveNotesLater(),
      saveQuestion: async (b) => {
        const q = await mapi.saveNotedQuestion(await ensureSaved(d), b.question_id, b.text, b.at ?? new Date().toISOString()).catch((e) => (showErr(e), null));
        if (!q) return null;
        b.question_id = q.id;
        if (current?.summary.id !== d.summary.id) return q.id;
        const old = current.questions.findIndex((x) => x.id === q.id);
        if (old >= 0) current.questions[old] = q;
        else current.questions.push(q);
        paintPeek();
        void updateCounts();
        return q.id;
      },
    });
    editor.set(d.notes);
    const ed = editor;
    const saveNotesLater = () => later("notes", async () => mapi.saveNotes(await ensureSaved(d), ed.get()));
    paintPage();
    if (m.recorded) void renderSuggestions(m.id);
  }

  function paintPage() {
    if (mode() !== "meeting" || !current) return;
    const m = current.summary;
    const took = m.recorded && m.ended_at ? formatClock(recordedAt(Date.parse(m.ended_at), Date.parse(m.started_at), current.gaps)) : "";
    put($("#when", viewEl), m.recorded || m.id ? longDate(m.started_at) : "Agora");
    put($("#situation", viewEl), situation(m, took));
    $<HTMLSelectElement>("#where", viewEl).disabled = m.recorded;
    paintTop();
    paintPeek();
    paintDock();
  }

  // ----- topo: começar a gravar, ou a ata -----
  function paintTop() {
    const el = document.getElementById("topSec");
    if (!el || !current) return;
    const m = current.summary;
    put(el, liveHere() ? "" : m.recorded ? ataHtml() : startHtml());
    const mt = el.querySelector<HTMLTextAreaElement>("#minutesText");
    if (mt && !mt.dataset.on) {
      mt.dataset.on = "1";
      mt.value = minutesDraft.get(m.id) ?? current.minutes?.draft ?? defaultMinutes(current);
      mt.oninput = () => {
        minutesDraft.set(m.id, mt.value);
        const n = document.getElementById("minutesNote");
        if (n) n.textContent = "Alterações não salvas.";
        scheduleAutosave(m.id);
      };
    }
  }

  function startHtml(): string {
    const remote = current!.summary.platform !== "presencial";
    const check = (ok: boolean, text: string) => `<span class="${ok ? "ok" : "bad"}">${icon(ok ? "i-check" : "i-warn")}${text}</span>`;
    const fix = (text: string, act = "") => `<div class="fix"><span>${text}</span>${act}</div>`;
    const live = ready?.engine === "parakeet" ? "Transcrição neste PC" : ready?.engine === "openai" ? "Transcrição pela OpenAI" : "Sem transcrição ao vivo";
    const job = openDownload();
    const dl = ready?.download;
    const busy = isLive();
    return `<div class="start" id="startBox"><div class="row"><button class="btn primary" type="button" data-act="rec"${starting || busy ? " disabled" : ""}>${icon("i-mic")}${starting ? "Começando…" : "Gravar"}</button>
        <div class="checks">${mic ? check(!mic.warning && Boolean(mic.in_use), esc(mic.in_use ?? "Nenhum microfone")) : ""}${remote ? check(true, "Som do computador") : ""}${ready ? check(ready.outcome === "live", live) : ""}
          <button class="link" type="button" data-sound="${sound?.on ? "stop" : "start"}">${sound?.on ? "Parar o teste" : "Testar o som"}</button></div></div>
      ${soundHtml()}
      ${busy ? fix("Há outra gravação em andamento. Encerre-a para gravar esta.") : ""}
      ${mic?.warning ? fix(esc(mic.warning), `<button class="btn" type="button" data-mic-change>Trocar o microfone</button>`) : ""}
      ${
        ready?.message
          ? fix(esc(ready.message), job ? downloadingHtml(job) : dl ? `<button class="btn" type="button" data-ready="download">Baixar o ${esc(dl.name)}, ${dl.approx_mb} MB</button>` : "")
          : ""
      }
      ${
        ready?.answers_off
          ? `<p>${esc(ready.answers_off)}${ready.no_credits ? ` <button class="link" type="button" data-ready="credits"${checkingCredits ? " disabled" : ""}>${checkingCredits ? "Conferindo…" : "Conferir os créditos de novo"}</button>` : ""}</p>`
          : ""
      }
      <p>Avise os participantes que a reunião será gravada (LGPD). ${esc(notice)}</p></div>`;
  }

  /** Texto da ata: "# " vira título, "- " vira lista. Nada além disso é interpretado. */
  function minutesHtml(text: string): string {
    let html = "";
    let items: string[] = [];
    const close = () => {
      if (items.length) html += `<ul>${items.join("")}</ul>`;
      items = [];
    };
    for (const raw of text.split("\n")) {
      const line = raw.trim();
      if (/^[-*•]\s+/.test(line)) {
        items.push(`<li>${esc(line.replace(/^[-*•]\s+/, ""))}</li>`);
        continue;
      }
      close();
      if (/^#+\s/.test(line)) html += `<h4>${esc(line.replace(/^#+\s+/, ""))}</h4>`;
      else if (line) html += `<p>${esc(line)}</p>`;
    }
    close();
    return html;
  }

  function ataHtml(): string {
    const d = current!;
    const m = d.summary;
    const job = openJobFor(m.id);
    const broke = m.end_reason ? `<div class="fix" role="note"><span>Interrompida: ${esc(m.end_reason)}</span></div>` : "";
    const box = (head: string, body: string) => `${broke}<div class="ata"><header>${head}</header>${body}</div>`;
    if (job && !d.turns.length) return box("<b>Transcrevendo a gravação</b>", `<p class="muted">Suas anotações já estão salvas. Pode fechar a página.</p>${progressHtml(job)}`);
    const again = job ? progressHtml(job) : "";
    if (editingMinutes)
      return box(
        `<b>Ata</b><span class="muted" id="minutesNote">Salva sozinha enquanto você escreve.</span><button class="btn" type="button" data-act="ata-done">Concluir</button>`,
        `<textarea class="minutes-edit" id="minutesText" aria-label="Rascunho da ata"></textarea>`,
      );
    const text = minutesDraft.get(m.id) ?? d.minutes?.draft;
    if (text) {
      const ok = Boolean(d.minutes?.approved) && !minutesDraft.has(m.id);
      return box(
        `<b>Ata</b>${ok ? tag("green", "Aprovada") : tag("amber", "Rascunho")}<button class="btn" type="button" data-act="ata-edit">Editar</button>${
          ok ? "" : `<button class="btn primary" type="button" data-act="ata-ok"${d.turns.length ? "" : " disabled"}>Aprovar</button>`
        }`,
        `${again}<div class="ata-text">${minutesHtml(text)}</div>${d.turns.length || ok ? "" : `<p class="muted">Sem falas transcritas, a ata não pode ser aprovada.</p>`}`,
      );
    }
    if (!d.turns.length)
      return box(
        `<b>Sem transcrição</b><button class="btn primary" type="button" data-act="retx">Transcrever a gravação</button>`,
        `<p class="muted">O áudio está guardado neste computador. Com a conversa transcrita, dá para pedir a ata.</p>`,
      );
    if (asked.has(m.id))
      return box(`<b>Ata</b><button class="btn" type="button" data-act="ata-ask">Copiar de novo</button>`, `${again}<p class="muted">Pedido copiado. Cole no Claude; o rascunho aparece aqui sozinho.</p>`);
    return box(
      `<b>Ata</b><button class="btn" type="button" data-act="ata-edit">Escrever</button><button class="btn primary" type="button" data-act="ata-ask">Copiar o pedido para o Claude</button>`,
      `${again}<p class="muted">O Claude lê a conversa e as suas anotações e devolve o rascunho aqui. Você aprova.</p>`,
    );
  }

  /** O pedido que o usuário cola no Claude. Ele lê e escreve pelo MCP do Pauta. */
  async function askMinutes() {
    const m = current!.summary;
    const text = `Use as ferramentas do Pauta. Leia a reunião com ler_transcricao (reuniao_id: ${m.id}) e escreva a ata dela em português, com os assuntos tratados, o que foi combinado, os próximos passos com o responsável e as perguntas em aberto. Use "# " nos títulos e "- " nas listas. Use só o que está na conversa e nas minhas anotações; o que não estiver claro, aponte como dúvida. Salve o texto com salvar_rascunho_ata.`;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      return hooks.toast("Não foi possível copiar o pedido.", "error");
    }
    asked.set(m.id, current!.minutes?.updated_at ?? "");
    paintTop();
  }
  // O Claude grava o rascunho por fora do app: a página confere enquanto espera.
  window.setInterval(async () => {
    const id = current?.summary.id;
    if (!id || mode() !== "meeting" || !asked.has(id)) return;
    const d = await mapi.getMeeting(id).catch(() => null);
    if (!d?.minutes || d.minutes.updated_at === asked.get(id)) return;
    asked.delete(id);
    hooks.toast("O rascunho da ata chegou.");
    await reloadCurrent();
  }, 4000);
  window.addEventListener("focus", () => {
    if (mode() === "meeting" && current?.summary.recorded && !liveHere() && !editingMinutes) void reloadCurrent();
  });

  function openJobFor(id: string) {
    return jobs.find((j) => j.meeting_id === id && isTranscribe(j) && jobIsOpen(j)) ?? null;
  }

  function lastEngineFor(id: string) {
    const done = jobs.filter((j) => j.meeting_id === id && j.kind === "transcribe_recording" && j.state === "done" && j.arg);
    return done.length ? engineName(done[done.length - 1].arg) : "";
  }

  /** "Parakeet: 14 de 35 falas · faltam ~18 s", com Cancelar e um medidor de 3 px. */
  function progressHtml(job: Job | null) {
    if (!job) return "";
    const eng = engineName(job.arg);
    let line: string;
    if (job.state === "queued") line = `${esc(eng)}: na fila (${jobPosition(jobs, job.id)}º)`;
    else if (!job.total) line = `${esc(eng)}: preparando…`;
    else {
      const rest = remaining(job);
      line = `${esc(eng)}: <span class="num">${job.done} de ${job.total}</span> ${plural(job.total, "fala")}${rest ? ` · faltam ~<span class="num">${rest}</span>` : ""}`;
    }
    return `<div class="progress" aria-live="polite"><div class="ln"><span>${line}</span><span class="grow"></span><button class="link" type="button" data-act="cancel-job" data-id="${esc(job.id)}">Cancelar</button></div>
      <div class="meter"><i style="width:${pctOf(job)}%"></i></div></div>`;
  }

  /** Tempo restante pelo ritmo até aqui: (agora − início) / feitas × faltam. */
  function remaining(j: Job): string {
    if (!j.started_at || !j.done || !j.total || j.done >= j.total) return "";
    const ms = ((Date.now() - j.started_at) / j.done) * (j.total - j.done);
    const s = Math.max(1, Math.round(ms / 1000));
    return s < 90 ? `${s} s` : `${Math.round(s / 60)} min`;
  }

  // ----- painel da direita: perguntas e conversa -----
  function paintPeek() {
    const d = mode() === "meeting" ? current : null;
    const has = Boolean(d && (d.summary.recorded || d.questions.length));
    peekEl.hidden = !has || !peekOpen;
    const btn = $("#peekBtn");
    btn.hidden = !has;
    btn.setAttribute("aria-expanded", String(has && peekOpen));
    $("#moreBtn").hidden = !d?.summary.id;
    if (!has) return;
    const n = d!.questions.length;
    if (peekOpen && tab === "perguntas") seen = n;
    btn.classList.toggle("new", !peekOpen && n > seen);
    const p = $("#tabPerguntas");
    put(p, `Perguntas <span class="n${n > seen ? " new" : ""}">${n}</span>`);
    p.setAttribute("aria-selected", String(tab === "perguntas"));
    $("#tabConversa").setAttribute("aria-selected", String(tab === "conversa"));
    if (!peekOpen) return;
    const stick = streamEl.scrollHeight - streamEl.scrollTop - streamEl.clientHeight < 60;
    put(streamEl, tab === "perguntas" ? questionsHtml() : convoHtml());
    if (tab === "conversa" && liveHere() && stick && !hit) streamEl.scrollTop = streamEl.scrollHeight;
  }

  const timeBtn = (iso: string) => {
    const t = recTime(iso);
    return t ? `<button class="num" type="button" data-act="jump" data-at="${esc(iso)}" title="Ver a conversa neste momento">${t}</button>` : "";
  };

  function questionsHtml(): string {
    const d = current!;
    const live = liveHere();
    const mine = new Set(editor?.get().map((b) => b.question_id));
    const seeking = live
      ? searching.map((s) => `<div class="q"><div class="who">${timeBtn(s.at_iso)}Cliente</div><h3>${esc(s.excerpt)}</h3><p class="muted">Procurando na base de normas…</p></div>`).reverse().join("")
      : "";
    if (!d.questions.length && !seeking)
      return `<p class="empty-line">${
        live && !snap.record_only
          ? "As perguntas do cliente aparecem aqui, com a resposta e a fonte."
          : live
            ? "Sem transcrição ao vivo, o Pauta não ouve as perguntas. Tecle / na página e escolha Pergunta do cliente."
            : "Nenhuma pergunta do cliente."
      }</p>`;
    return seeking + d.questions.slice().reverse().map((q) => questionHtml(q, mine.has(q.id), live)).join("");
  }

  function questionHtml(q: MeetingQuestion, manual: boolean, live: boolean): string {
    const act = (name: string, label: string) => `<button class="btn" type="button" data-act="${name}" data-id="${esc(q.id)}">${label}</button>`;
    const x = deep.get(q.id);
    const body = q.answer
      ? `<p>${esc(plain(q.answer))}</p>${q.sources
          .map((s) => `<div class="cite"><b>${esc(s.title)}, ${esc(s.locator)}</b><q>${esc(s.excerpt)}</q><small>${esc(hostOf(s.source_url))}</small></div>`)
          .join("")}${x?.open ? deepHtml(x) : ""}`
      : `<p class="muted">${manual ? "Guardada nas pendentes para responder depois." : "Sem resposta com fonte. Guardada nas pendentes."}</p>`;
    const state = q.state === "respondida" ? tag("green", "Respondida") : q.state === "virou_email" ? tag("green", "Respondida por e-mail") : "";
    return `<div class="q"><div class="who">${timeBtn(q.at_iso)}${manual ? "Anotada por você" : "Cliente"}${q.answer ? tag("amber", "Não revisado") : ""}${state}</div><h3>${esc(q.excerpt)}</h3>${body}
      <div class="act">${
        q.answer
          ? act("q-page", "Levar para a página") + act("q-copy", "Copiar") + act("q-deep", x?.loading ? "Aprofundando…" : x?.open ? "Recolher" : "Aprofundar")
          : act("q-todo", "Virar tarefa")
      }${!live && q.state === "pendente" ? act("q-done", "Marcar respondida") + act("q-mail", "Responder por e-mail") : ""}</div></div>`;
  }

  function deepHtml(x: { error?: string; data?: Deepening }): string {
    if (x.error) return `<p class="warn-line">${esc(x.error)}</p>`;
    if (!x.data) return "";
    const d = x.data;
    const part = (title: string, html: string) => (html ? `<h4>${title}</h4>${html}` : "");
    return `<div class="deep">${part("Por quê", d.why.map((w) => `<p>${esc(w)}</p>`).join(""))}${part(
      "Quem faz o quê",
      d.who.map((a) => `<p><b>${esc(a.agent)}</b>: ${esc(a.action)}</p>`).join("") + d.gaps.map((g) => `<p class="muted">Sem fonte na base: ${esc(g)}</p>`).join(""),
    )}${part("Fontes", d.sources.map((s) => `<p class="muted">${esc(s.title)}, ${esc(s.locator)}</p>`).join(""))}</div>`;
  }

  async function deepen(q: MeetingQuestion) {
    const x = deep.get(q.id);
    if (x?.loading) return;
    if (x?.data) {
      x.open = !x.open;
      return paintPeek();
    }
    deep.set(q.id, { open: false, loading: true });
    paintPeek();
    try {
      deep.set(q.id, { open: true, data: await mapi.deepenQuestion(current!.summary.id, q.id) });
    } catch (e) {
      deep.set(q.id, { open: true, error: errText(e) });
    }
    paintPeek();
  }

  function turnHtml(t: MeetingTurn, hl: (s: string) => string = esc) {
    const other = t.origin === "outros";
    return `<div class="turn${other ? "" : " eu"}${t.id === hit ? " hit" : ""}"><span class="num" title="${hhmm(t.at_iso)}">${recTime(t.at_iso)}</span><div><b>${other ? "Cliente" : "Eu"}</b><p>${hl(t.text)}</p></div></div>`;
  }

  function convoHtml(): string {
    const d = current!;
    const live = liveHere();
    const job = openJobFor(d.summary.id);
    if (live) {
      const part = livePartial ? `<div class="turn partial${livePartial.origin === "outros" ? "" : " eu"}"><span class="num"></span><div><b>${livePartial.origin === "outros" ? "Cliente" : "Eu"}</b><p>${esc(livePartial.text)}</p></div></div>` : "";
      if (d.turns.length || part) return d.turns.map((t) => turnHtml(t)).join("") + part;
      return `<p class="empty-line">${snap.record_only ? "A conversa aparece aqui depois da chamada." : "Ouvindo…"}</p>`;
    }
    if (!d.turns.length) return `<p class="empty-line">${job ? "A conversa aparece quando a transcrição terminar." : "Sem transcrição."}</p>`;
    const eng = lastEngineFor(d.summary.id);
    return `<label class="search tx-search">${icon("i-search")}<input type="search" id="txQ" placeholder="Buscar na conversa" aria-label="Buscar na conversa" autocomplete="off" /></label>
      <div id="txList">${turnsHtml()}</div>${eng ? `<p class="muted by">Transcrita com ${esc(eng)}.</p>` : ""}`;
  }

  function turnsHtml() {
    const d = current!;
    const q = txSearch.trim().toLowerCase();
    const shown = q ? d.turns.filter((t) => t.text.toLowerCase().includes(q)) : d.turns;
    const re = q ? new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi") : null;
    const hl = (s: string) => (re ? esc(s).replace(re, (x) => `<mark>${x}</mark>`) : esc(s));
    return shown.map((t) => turnHtml(t, hl)).join("") || `<p class="empty-line">Nada encontrado.</p>`;
  }
  streamEl.addEventListener("input", (e) => {
    const t = e.target as HTMLInputElement;
    if (t.id !== "txQ") return;
    txSearch = t.value;
    $("#txList").innerHTML = turnsHtml();
  });

  function setTab(t: "perguntas" | "conversa") {
    tab = t;
    txSearch = "";
    painted.delete(streamEl);
    paintPeek();
    streamEl.scrollTop = t === "conversa" && liveHere() ? streamEl.scrollHeight : 0;
  }

  /** Clique na hora de uma anotação ou pergunta: a conversa naquele momento. */
  function jump(iso: string) {
    const turns = current?.turns ?? [];
    if (!turns.length) return hooks.toast("Ainda não há conversa transcrita para mostrar.");
    const at = Date.parse(iso) + 1000;
    hit = (turns.filter((t) => Date.parse(t.at_iso) <= at).at(-1) ?? turns[0]).id;
    peekOpen = true;
    setTab("conversa");
    streamEl.querySelector(".turn.hit")?.scrollIntoView({ block: "center" });
    window.setTimeout(() => {
      hit = null;
      streamEl.querySelector(".turn.hit")?.classList.remove("hit");
      painted.delete(streamEl);
    }, 2600);
  }

  // ----- barra da gravação -----
  function paintDock() {
    const on = mode() === "meeting" && liveHere();
    const off = snap.stopping ? " disabled" : "";
    put(
      dockEl,
      !on
        ? ""
        : `${micSilent && !snap.paused && !snap.stopping ? `<div class="dock-warn" role="alert">${icon("i-warn")}${SILENT_MIC}<button class="btn" type="button" data-mic-change>Trocar o microfone</button></div>` : ""}
          <div class="dock${snap.paused ? " paused" : ""}" role="toolbar" aria-label="Gravação"><span class="live" aria-hidden="true"></span><span class="num clock" role="timer" data-liveclock>${liveClock()}</span><span class="sep"></span>
            <span class="lev${micSilent ? " off" : ""}" title="Seu microfone">${icon("i-mic")}<i data-lev="mic"></i></span>${
              current!.summary.platform === "presencial" ? "" : `<span class="lev" title="Som do computador">${icon("i-pc")}<i data-lev="computer"></i></span>`
            }<span class="sep"></span>
            <button class="btn" type="button" data-act="pause"${off}>${icon(snap.paused ? "i-play" : "i-pause")}${snap.paused ? "Retomar" : "Pausar"}</button>
            <button class="btn danger" type="button" data-act="stop"${off}>${icon("i-stop")}${snap.stopping ? "Encerrando…" : "Encerrar"}</button>
            <button class="btn icon" type="button" data-act="mini" title="Janelinha sobre a chamada" aria-label="Janelinha sobre a chamada">${icon("i-open")}</button></div>`,
    );
  }
  void mapi.onLiveLevel((l) => {
    if (l.mic_silent !== micSilent) {
      micSilent = l.mic_silent;
      paintDock();
    }
    for (const k of ["mic", "computer"] as const) {
      dockEl.querySelector<HTMLElement>(`[data-lev="${k}"]`)?.style.setProperty("--v", `${loudness(l[k] ?? 0)}%`);
    }
  });

  /** Contexto que chega sozinho: cada sugestão vem com o motivo e um Confirmar. */
  async function renderSuggestions(id: string) {
    const s = await mapi.suggestContext(id).catch(() => null);
    const box = document.getElementById("ctxSec");
    if (!box || !s || current?.summary.id !== id) return;
    const items: string[] = [];
    if (s.title) items.push(`<li><span>Título: ${esc(s.title)}<small>da primeira pergunta do cliente</small></span><button class="link" type="button" data-ctx="title">Usar</button></li>`);
    if (s.client_name) items.push(`<li><span>Cliente: ${esc(s.client_name)}<small>${esc(s.client_evidence ?? "")}</small></span><button class="link" type="button" data-ctx="client">Confirmar</button></li>`);
    s.participants.forEach((p, i) =>
      items.push(`<li><span>Participante: ${esc(p.name)} &lt;${esc(p.email)}&gt;<small>${esc(p.evidence)}</small></span><button class="link" type="button" data-ctx="p${i}">Confirmar</button></li>`),
    );
    box.hidden = !items.length;
    box.innerHTML = items.length ? `<h2 class="muted">O Pauta reconheceu</h2><ul class="lines">${items.join("")}</ul>` : "";
    box.querySelectorAll<HTMLButtonElement>("[data-ctx]").forEach((b) => {
      b.onclick = async () => {
        b.disabled = true;
        const k = b.dataset.ctx!;
        try {
          if (k === "title") await mapi.updateMeetingInfo(id, s.title, null);
          else if (k === "client") await mapi.setMeetingClient(id, s.client_name!, s.client_key);
          else {
            const p = s.participants[Number(k.slice(1))];
            await mapi.addParticipant(id, p.name, p.email);
          }
        } catch (e) {
          showErr(e);
        }
        await reloadCurrent();
        void updateCounts();
        void renderSuggestions(id);
      };
    });
  }

  // ---------- ata ----------
  /** Salva o rascunho da ata sozinho, 1,5 s depois da última tecla. Editar ata aprovada a devolve a rascunho. */
  function scheduleAutosave(mid: string) {
    const t = autosaveTimers.get(mid);
    if (t !== undefined) window.clearTimeout(t);
    autosaveTimers.set(mid, window.setTimeout(() => void autosave(mid), 1500));
  }

  async function autosave(mid: string) {
    autosaveTimers.delete(mid);
    const text = minutesDraft.get(mid);
    if (text === undefined) return;
    try {
      await mapi.saveMinutes(mid, text, false);
      if (minutesDraft.get(mid) === text) minutesDraft.delete(mid);
      if (current && current.summary.id === mid) {
        current.minutes = { id: current.minutes?.id ?? "", draft: text, approved: false, updated_at: new Date().toISOString() };
      }
      const n = document.getElementById("minutesNote");
      if (n && current?.summary.id === mid && !minutesDraft.has(mid)) n.textContent = "Rascunho salvo.";
    } catch {
      const n = document.getElementById("minutesNote");
      if (n && current?.summary.id === mid) n.textContent = "Não foi possível salvar sozinha. Tente Concluir.";
    }
  }

  async function flushOne(mid: string) {
    const t = autosaveTimers.get(mid);
    if (t !== undefined) window.clearTimeout(t);
    await autosave(mid);
  }

  /** Guarda o que falta da página e das atas (chamado antes de fechar o app). */
  async function flush() {
    for (const [mid, t] of autosaveTimers) window.clearTimeout(t), autosaveTimers.delete(mid);
    await Promise.all([flushPage(), ...[...minutesDraft.keys()].map((mid) => autosave(mid))]);
  }

  /** Apaga de vez: pede confirmação. */
  async function deleteCurrent() {
    if (mode() !== "meeting" || !current) return;
    const m = current.summary;
    if (!m.id) return backToList();
    if (isLive(m.id)) return hooks.toast("Encerre a gravação antes de excluir a reunião.");
    const ok = await openNoticeDialog({
      title: "Excluir reunião",
      lead: `“${titleOf(m) || "Sem título"}” sai deste computador com a gravação, a conversa, as anotações, as perguntas e a ata. Não há Lixeira para reuniões: não pode ser desfeito.`,
      details: [],
      safeLabel: "Cancelar",
      actionLabel: "Excluir",
      actionStyle: "danger",
    });
    if (!ok) return;
    try {
      for (const k of [...waiting.keys()]) window.clearTimeout(waiting.get(k)!.timer), waiting.delete(k);
      await mapi.deleteMeeting(m.id);
      minutesDraft.delete(m.id);
      hooks.toast("Reunião excluída deste computador.");
      backToList();
    } catch (e) {
      showErr(e);
    }
  }

  // ---------- gravação ----------
  async function startRec() {
    const d = current;
    if (!d || starting || isLive()) return;
    starting = true;
    dropSound();
    try {
      const id = await ensureSaved(d);
      await flushPage();
      // O aviso fica à vista, abaixo do botão: clicar em Gravar é a confirmação de que os
      // participantes foram avisados (decisão do usuário: só o texto, sem caixa de marcar).
      await mapi.startLive(id, notice);
      starting = false;
      await reloadCurrent();
      editor?.focusEnd();
    } catch (e) {
      starting = false;
      paintTop();
      hooks.alert("A gravação não começou", errText(e));
    }
  }

  async function resume(id: string) {
    // O clique pode chegar antes de a gravação acabar de encerrar.
    if (isLive(id)) {
      if (snap.stopping) resumeId = id;
      return;
    }
    if (isLive()) return hooks.toast("Há outra gravação em andamento. Encerre-a antes de continuar esta.");
    await mapi.startLive(id).catch((e) => hooks.alert("A gravação não continuou", errText(e)));
  }

  async function stopRec() {
    const id = snap.meeting_id;
    if (!id || snap.stopping) return;
    hooks.toast("Gravação encerrada.", "info", { label: "Continuar gravando", run: () => void resume(id) });
    await mapi.stopLive().catch(showErr);
  }

  /** "Gravando 12:04" no topo da lateral: só existe enquanto há gravação. */
  function paintLiveNav() {
    const nav = $("#liveNav");
    nav.hidden = !isLive();
    nav.classList.toggle("paused", snap.paused);
    $("#liveNavLabel").textContent = snap.stopping ? "Encerrando…" : snap.paused ? "Pausada" : "Gravando";
    $("#liveNavClock").textContent = liveClock();
  }

  // Estado do backend: vale para o que foi feito aqui, na janelinha e na bandeja.
  function syncLive(s: LiveSnapshot) {
    const before = snap.meeting_id;
    snap = s;
    snapAt = Date.now();
    if (s.meeting_id !== before) {
      livePartial = null;
      searching = [];
      micSilent = false;
    }
    paintLiveNav();
    if (mode() === "meetings") renderList();
    if (before && !s.meeting_id) {
      if (current?.summary.id === before) void reloadCurrent();
      void refresh();
      const again = resumeId === before;
      resumeId = null;
      if (again) void resume(before);
      return;
    }
    // Começou por fora da página aberta (janelinha, continuar): relê o que mudou.
    if (s.meeting_id && s.meeting_id !== before && current?.summary.id === s.meeting_id && !starting) void reloadCurrent();
    if (s.meeting_id !== before) void updateCounts();
    paintPage();
  }

  // ---------- Transcrever de novo ----------
  async function askRetranscribe() {
    if (!current) return;
    const m = current.summary;
    const [info, rec] = await Promise.all([loadTinfo(), mapi.getRecordingInfo(m.id).catch(() => null), loadReady()]);
    if (rec && !rec.has_recording) {
      hooks.alert("Sem gravação local", "Esta reunião não tem gravação neste computador para transcrever de novo.");
      return;
    }
    const engines = info?.engines ?? [];
    const usable = engines.filter((e) => e.available);
    // Conta sem créditos: a OpenAI falharia; começa por um motor local, de preferência já baixado.
    const broke = Boolean(ready?.no_credits);
    const local = usable.filter((e) => e.id !== "openai");
    const pick =
      (broke ? (local.find((e) => e.downloaded) ?? local[0]) : undefined) ?? usable.find((e) => e.recommended) ?? usable.find((e) => e.id === info?.settings.local_engine) ?? usable[0];
    const d = dialog("retxDlg", "Transcrever de novo");
    d.querySelector(".dbody")!.innerHTML = engines.length
      ? `${engineChoices(engines, "eng", pick?.id ?? null, (e) => (e.id === "openai" ? (broke ? "Sem créditos" : "") : e.downloaded ? "Baixado" : `Baixa ${e.approx_mb} MB`))}
        <p class="dnote">As falas atuais só são trocadas quando a nova transcrição terminar.${m.minutes_approved ? " Aí a ata aprovada volta para rascunho, para você revisar com o texto novo." : ""}</p>`
      : `<p>Nenhum motor de transcrição disponível.</p>`;
    d.querySelector(".dfoot")!.innerHTML = `<button class="btn" type="button" data-x>Cancelar</button><button class="btn primary" type="button" id="retxGo"${pick ? "" : " disabled"}>Transcrever</button>`;
    d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
    $<HTMLButtonElement>("#retxGo", d).onclick = async () => {
      const eng = d.querySelector<HTMLInputElement>("input[name=eng]:checked")?.value as EngineId | undefined;
      if (!eng) return;
      d.close();
      // Só enfileira: a resposta é imediata e o andamento chega pelo evento da fila. Motor
      // ainda não baixado: o download entra antes, e a transcrição espera por ele.
      try {
        const e = engines.find((x) => x.id === eng)!;
        if (e.id !== "openai" && !e.downloaded && !openDownload(e.id)) {
          if (!(await offerDownload({ id: e.id, name: e.name, approx_mb: e.approx_mb }, " Em seguida a gravação é transcrita."))) return;
        }
        await mapi.transcribeRecording(m.id, eng);
      } catch (e) {
        hooks.toast(`Não foi possível transcrever a gravação: ${errText(e)}`, "error");
      }
    };
    if (!d.open) d.showModal();
    $<HTMLButtonElement>("#retxGo", d).focus();
  }

  /** Lista branca com réguas: o recomendado marcado, o indisponível desabilitado com o motivo. */
  function engineChoices(engines: EngineInfo[], name: string, checked: string | null, side: (e: EngineInfo) => string) {
    return `<div class="choices" role="radiogroup" aria-label="Motor">${engines
      .map(
        (e) => `<label class="${e.available ? "" : "off"}"><input type="radio" name="${name}" value="${e.id}"${e.id === checked ? " checked" : ""}${e.available ? "" : " disabled"} />
          <span class="t">${esc(e.name)}${e.recommended ? `<span class="rec">Recomendado</span>` : ""}<small>${esc(e.available ? (e.speed_hint ?? "") : (e.unavailable_reason ?? "Indisponível neste computador"))}</small></span>
          <span class="s" data-side="${e.id}">${side(e)}</span></label>`,
      )
      .join("")}</div>`;
  }

  // ---------- fila de trabalhos ----------
  const pctOf = (j: Job) => (j.total ? Math.min(100, Math.floor((j.done / j.total) * 100)) : 0);
  const jobWhat = (j: Job) => {
    if (j.kind === "download_model") return `Baixar ${engineName(jobEngine(j))}`;
    const m = list.find((x) => x.id === j.meeting_id) ?? (current?.summary.id === j.meeting_id ? current.summary : null);
    return m ? m.client_name || m.title : "Reunião";
  };

  /** Pé da lateral: a fila só quando há trabalho rodando. */
  function renderStatusJob() {
    const el = $<HTMLButtonElement>("#statJob");
    const j = jobs.find((x) => x.state === "running");
    el.hidden = !j;
    if (!j) return;
    el.innerHTML = `${j.kind === "download_model" ? "Baixando" : "Transcrevendo"} ${esc(jobWhat(j).replace(/^Baixar /, ""))} <span class="num">${pctOf(j)}%</span><span class="meter"><i style="width:${pctOf(j)}%"></i></span>`;
  }

  function openQueue() {
    const d = dialog("queueDlg", "Fila de trabalhos");
    d.querySelector(".dfoot")!.innerHTML = `<button class="btn primary" type="button" data-x>Fechar</button>`;
    d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
    renderQueue();
    if (!d.open) d.showModal();
  }

  function renderQueue() {
    const d = document.getElementById("queueDlg") as HTMLDialogElement | null;
    if (!d) return;
    const shown = [...jobs.filter(jobIsOpen), ...jobs.filter((j) => !jobIsOpen(j)).reverse()].slice(0, 12);
    const stateText = (j: Job) =>
      j.state === "queued" ? `Na fila (${jobPosition(jobs, j.id)}º)` : j.state === "done" ? "Concluída" : j.state === "failed" ? "Falhou" : "Cancelada";
    d.querySelector(".dbody")!.innerHTML = shown.length
      ? `<ul class="jobs">${shown
          .map(
            (j) => `<li><span>${esc(jobWhat(j))}<small>${j.kind === "download_model" ? "Download do motor" : esc(engineName(j.arg))}${j.state === "failed" && j.error ? ` · ${esc(j.error)}` : ""}</small></span>
              <span>${j.state === "running" ? `<span class="meter"><i style="width:${pctOf(j)}%"></i></span>` : `<span class="muted">${stateText(j)}</span>`}</span>
              <span>${jobIsOpen(j) ? `<button class="link" type="button" data-act="cancel-job" data-id="${esc(j.id)}">Cancelar</button>` : j.meeting_id ? `<button class="link" type="button" data-open-meet="${esc(j.meeting_id)}">Abrir</button>` : ""}</span></li>`,
          )
          .join("")}</ul>`
      : `<p>Nada na fila.</p>`;
    d.querySelectorAll<HTMLButtonElement>("[data-open-meet]").forEach((b) => {
      b.onclick = () => {
        d.close();
        void openMeeting(b.dataset.openMeet!);
      };
    });
  }

  function onJobChange(every: Job[], changed: Job | null) {
    jobs = every;
    renderStatusJob();
    const q = document.getElementById("queueDlg") as HTMLDialogElement | null;
    if (q?.open) renderQueue();
    if (mode() === "meetings") renderList();
    paintPage();
    if (changed?.kind === "download_model" && !jobIsOpen(changed)) void downloadEnded(changed);
    if (!changed || !isTranscribe(changed) || jobIsOpen(changed)) return;
    if (changed.kind === "transcribe_recording") {
      if (changed.state === "done") hooks.toast("Transcrição concluída.");
      else if (changed.state === "failed") hooks.toast(`Não foi possível transcrever a gravação: ${changed.error ?? ""}`, "error");
      else hooks.toast("Transcrição cancelada. As falas atuais ficam.");
    }
    if (current && changed.meeting_id === current.summary.id) void reloadCurrent();
    void refresh();
  }

  /** Baixou: avisa quantas gravações esperavam por um motor. O diálogo da transcrição, se
   *  aberto, mostra o resultado nele mesmo. */
  async function downloadEnded(j: Job) {
    await Promise.all([loadTinfo(), loadPending(), loadReady()]);
    notice = await mapi.getLgpdNotice().catch(() => notice);
    paintTop();
    if (document.querySelector("#transcDlg[open]")) return;
    const name = engineName(jobEngine(j));
    if (j.state === "failed") return hooks.toast(`Não foi possível baixar o ${name}: ${j.error ?? ""}`, "error");
    if (j.state !== "done") return;
    const n = pending?.items.length ?? 0;
    hooks.toast(n ? `${name} baixado. ${n} ${n > 1 ? "gravações esperam" : "gravação espera"} transcrição na lista de reuniões.` : `${name} baixado.`);
  }

  function onLive(u: LiveUpdate) {
    const here = liveHere() ? current : null;
    switch (u.kind) {
      case "partial":
        livePartial = { origin: u.origin, text: u.text };
        break;
      case "turn":
        if (livePartial?.origin === u.turn.origin) livePartial = null;
        if (here && !here.turns.some((t) => t.id === u.turn.id)) here.turns.push(u.turn);
        break;
      case "searching":
        searching.push({ excerpt: u.excerpt, at_iso: u.at_iso });
        break;
      case "question":
        searching = searching.filter((s) => s.at_iso !== u.question.at_iso);
        if (here && !here.questions.some((q) => q.id === u.question.id)) here.questions.push(u.question);
        void updateCounts();
        break;
      case "cost":
        if (u.warn && !budgetWarned) {
          budgetWarned = true;
          hooks.toast("O gasto da OpenAI está perto do teto do mês. Veja em Mais › OpenAI e custos.");
        }
        return;
      case "backfilled":
        hooks.toast(u.turns ? `Suas falas transcritas: ${u.turns}.` : "Nenhuma fala sua reconhecível na gravação.");
        void reloadCurrent();
        return;
      case "reconnected":
        hideErrorToast();
        hooks.toast("Transcrição ao vivo reconectada.");
        return;
      case "error":
        // Persistente e acima dos modais.
        hooks.toast(`Falha na transcrição ao vivo: ${u.message}`, "error");
        return;
      case "no_voice":
        hooks.toast(u.message, "error");
        return;
      case "ended":
        // O fim vale quando o estado ao vivo fica vazio (syncLive).
        return;
    }
    paintPeek();
  }

  // ---------- diálogos ----------
  function dialog(id: string, title: string, wide = false): HTMLDialogElement {
    let d = document.getElementById(id) as HTMLDialogElement | null;
    if (!d) {
      d = document.createElement("dialog");
      d.id = id;
      if (wide) d.className = "wide";
      d.setAttribute("aria-labelledby", `${id}T`);
      document.body.appendChild(d);
      // Enter num campo de uma linha aciona o botão principal, como nos diálogos de e-mail.
      d.addEventListener("keydown", (e) => {
        const t = e.target as HTMLInputElement;
        if (e.key !== "Enter" || t.tagName !== "INPUT" || ["checkbox", "file", "radio", "search"].includes(t.type)) return;
        const primary = d!.querySelector<HTMLButtonElement>(".dfoot .btn.primary");
        if (primary && !primary.disabled) {
          e.preventDefault();
          primary.click();
        }
      });
    }
    d.innerHTML = `<div class="titlebar"><button class="close" type="button" aria-label="Fechar" title="Fechar" data-close><svg class="i" aria-hidden="true"><use href="#i-x"/></svg></button><h1 id="${id}T">${esc(title)}</h1></div><div class="dbody"></div><div class="dfoot"></div>`;
    d.querySelector<HTMLButtonElement>("[data-close]")!.onclick = () => d!.close();
    return d;
  }

  /** Reuniões › Base de normas…: busca na base e gerência das normas importadas. */
  async function openNorms() {
    const d = dialog("normsDlg", "Base de normas", true);
    let lastQuery = "";
    const runSearch = async () => {
      const q = $<HTMLInputElement>("#lawQ", d).value.trim();
      lastQuery = q;
      const out = $("#lawHits", d);
      if (!q) {
        out.innerHTML = "";
        return;
      }
      const hits = await mapi.searchNorms(q, false).catch(() => []);
      out.innerHTML = hits.length
        ? hits
            .map(
              (h) => `<div class="cite"><span class="ref">${esc(h.title)} · ${esc(h.locator)} · ${esc(hostOf(h.source))} · ${h.is_valid_official ? "conferida" : "pendente de conferência"}</span><q>${esc(h.text.slice(0, 600))}</q></div>`,
            )
            .join("")
        : `<p class="muted">Nada na base para “${esc(q)}”. Importe a norma abaixo.</p>`;
    };
    const render = async () => {
      const norms = await mapi.listNorms().catch(() => []);
      d.querySelector(".dbody")!.innerHTML = `
        <form class="ask" id="lawForm"><input id="lawQ" type="search" placeholder="Buscar na base de normas" aria-label="Buscar na base de normas" value="${esc(lastQuery)}" /><button class="btn" type="submit">Buscar</button></form>
        <div id="lawHits"></div>
        <p class="dsub">Normas</p>
        <p class="muted">Só normas conferidas, de fonte oficial e revisadas nos últimos 120 dias sustentam respostas ao vivo. Importações entram pendentes até você conferir o texto na fonte.</p>
        <ul class="laws">${
          norms
            .map(
              (n) => `<li><span>${esc(n.title)}</span><span class="acts"><span class="num ${n.is_valid_official ? "ok" : "pend"}">${
                n.is_valid_official ? `Conferida · ${esc(n.reviewed)}` : n.state === "conferida" ? "Revisão vencida" : "Pendente"
              }</span><button class="btn sm" type="button" data-confer="${esc(n.id)}">Conferi hoje</button><button class="btn sm danger" type="button" data-ndel="${esc(n.id)}">Excluir</button></span><small>${esc(hostOf(n.source))} · ${n.chunks_count} trechos</small></li>`,
            )
            .join("") || `<li><span>Nenhuma norma.</span></li>`
        }</ul>
        <p class="dsub">Importar documento</p>
        <form class="mform" id="impForm" novalidate>
          <label class="field"><span>Arquivo</span><input id="impFile" type="file" accept=".pdf,.docx,.xlsx,.txt,.md" /></label>
          <label class="field"><span>Título</span><input id="impTitle" placeholder="Ex.: LC 214/2025" /></label>
          <label class="field"><span>Assunto</span><input id="impSubj" placeholder="Ex.: Reforma Tributária" /></label>
          <label class="field"><span>Fonte oficial</span><input id="impSrc" placeholder="https://www.planalto.gov.br/…" /></label>
          <label class="field"><span>Publicação</span><input id="impPub" type="date" /></label>
          <label class="field"><span>Vigência</span><input id="impEff" type="date" /></label>
          <p class="err-line" id="impErr" hidden></p>
        </form>`;
      d.querySelector(".dfoot")!.innerHTML = `<button class="btn" type="button" data-x>Fechar</button><button class="btn primary" type="button" id="impGo">Importar</button>`;
      d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
      $("#lawForm", d).onsubmit = (e) => {
        e.preventDefault();
        void runSearch();
      };
      if (lastQuery) void runSearch();
      d.querySelectorAll<HTMLButtonElement>("[data-confer]").forEach((b) => {
        b.onclick = async () => {
          try {
            const full = await mapi.getNorm(b.dataset.confer!);
            const s = full.summary;
            await mapi.saveNorm({
              id: s.id, title: s.title, subject: s.subject, source: s.source, state: "conferida",
              published: s.published, effective: s.effective, reviewed: new Date().toISOString().slice(0, 10),
              chunks: full.chunks.map((c) => ({ locator: c.locator, text: c.text })),
            });
            await render();
          } catch (e) {
            showErr(e);
          }
        };
      });
      d.querySelectorAll<HTMLButtonElement>("[data-ndel]").forEach((b) => {
        b.onclick = async () => {
          const ok = await openNoticeDialog({ title: "Excluir norma", lead: "A norma e os trechos saem da base deste computador.", details: [], safeLabel: "Cancelar", actionLabel: "Excluir", actionStyle: "danger" });
          if (!ok) return;
          await mapi.deleteNorm(b.dataset.ndel!).catch((e) => showErr(e));
          await render();
        };
      });
      const impGo = $<HTMLButtonElement>("#impGo", d);
      const impReady = () => {
        impGo.disabled = !(
          $<HTMLInputElement>("#impFile", d).files?.length &&
          $<HTMLInputElement>("#impTitle", d).value.trim() &&
          $<HTMLInputElement>("#impSrc", d).value.trim()
        );
      };
      ["#impFile", "#impTitle", "#impSrc"].forEach((sel) => {
        const el = $<HTMLInputElement>(sel, d);
        el.oninput = impReady;
        el.onchange = impReady;
      });
      impReady();
      impGo.onclick = async () => {
        const err = $("#impErr", d);
        const file = $<HTMLInputElement>("#impFile", d).files?.[0];
        const title = $<HTMLInputElement>("#impTitle", d).value.trim();
        const source = $<HTMLInputElement>("#impSrc", d).value.trim();
        const show = (t: string) => ((err.hidden = false), (err.textContent = t));
        if (!file) return show("Escolha o arquivo.");
        if (!title || !source) return show("Informe título e fonte oficial.");
        if (file.size > 100 * 1024 * 1024) return show("Arquivo acima de 100 MB.");
        try {
          const bytes = Array.from(new Uint8Array(await file.arrayBuffer()));
          await mapi.importNormFile({
            file_name: file.name, bytes, title, subject: $<HTMLInputElement>("#impSubj", d).value.trim(), source,
            published: $<HTMLInputElement>("#impPub", d).value, effective: $<HTMLInputElement>("#impEff", d).value,
          });
          hooks.toast("Norma importada como pendente. Confira o texto na fonte e marque “Conferi hoje”.");
          await render();
        } catch (e) {
          show(errText(e));
        }
      };
    };
    await render();
    if (!d.open) d.showModal();
    $<HTMLInputElement>("#lawQ", d).focus();
  }

  async function openTraining() {
    const d = dialog("trainDlg", "Treinamento", true);
    let items: TrainingItem[] = await mapi.listTraining().catch(() => []);
    let idx = 0;
    const render = (feedback = "", answer = "") => {
      const it = items[idx];
      d.querySelector(".dbody")!.innerHTML = it
        ? `<p>Exercícios ligados à base de normas, com os de mais lacunas primeiro. A correção é local e gratuita.</p>
          <div class="train-nav"><select id="trSel" aria-label="Exercício">${items
            .map((x, i) => `<option value="${i}"${i === idx ? " selected" : ""}>${esc(x.topic)}${x.last_gaps ? ` · ${x.last_gaps} lacuna(s)` : x.last_gaps === 0 ? " · ok" : ""}</option>`)
            .join("")}</select></div>
          <div class="train-q"><b>${esc(it.topic)} · ${esc(it.reference_text)}</b><p>${esc(it.question)}</p></div>
          <textarea class="train-answer" id="trAns" placeholder="Escreva como você responderia ao cliente…">${esc(answer)}</textarea>
          <div class="train-fb">${feedback}</div>`
        : `<p>Nenhum exercício disponível.</p>`;
      d.querySelector(".dfoot")!.innerHTML = `<button class="btn" type="button" data-x>Cancelar</button><button class="btn primary" type="button" id="trGo"${it ? "" : " disabled"}>Corrigir</button>`;
      d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
      const sel = d.querySelector<HTMLSelectElement>("#trSel");
      if (sel) sel.onchange = () => ((idx = Number(sel.value)), render());
      const trGo = $<HTMLButtonElement>("#trGo", d);
      const trAns = d.querySelector<HTMLTextAreaElement>("#trAns");
      if (trAns) {
        trGo.disabled = !trAns.value.trim();
        trAns.oninput = () => (trGo.disabled = !trAns.value.trim());
      }
      trGo.onclick = async () => {
        const ans = $<HTMLTextAreaElement>("#trAns", d).value;
        if (!ans.trim()) return;
        const ev = await mapi.submitTraining(it.id, ans).catch((e) => (showErr(e), null));
        if (!ev) return;
        const fb = `<p><b>Conceitos encontrados: ${ev.matched.length}/${ev.total}</b></p>
          ${ev.matched.length ? `<p class="ok">Presentes: ${ev.matched.map(esc).join(", ")}</p>` : ""}
          ${ev.missing.length ? `<p class="miss">Faltaram: ${ev.missing.map(esc).join(", ")}</p>` : ""}
          <p>Confira em: ${esc(ev.reference_text)}</p>`;
        items = await mapi.listTraining().catch(() => items);
        idx = Math.max(0, items.findIndex((x) => x.id === it.id));
        render(fb, ans);
      };
    };
    render();
    if (!d.open) d.showModal();
  }

  async function openOpenAi() {
    const d = dialog("openaiDlg", "OpenAI e custos");
    const usd = (v: number) => `US$ ${v.toFixed(2).replace(".", ",")}`;
    const render = async (msg = "") => {
      const s = await mapi.getOpenAiStatus().catch(() => null);
      if (!s) return;
      const pct = Math.min(100, Math.round(s.budget.fraction * 100));
      d.querySelector(".dbody")!.innerHTML = `
        <p>Usada só nas reuniões: respostas com fonte e, sem o Parakeet, a transcrição ao vivo. A chave fica cifrada neste computador.</p>
        <div class="budget-grid">
          <span>Chave</span><span>${s.has_key ? `<span class="num">${esc(s.masked_key ?? "")}</span> <button class="btn sm" type="button" id="keyDel">Remover</button>` : `<input id="keyIn" type="password" placeholder="sk-…" autocomplete="off" />`}</span>
          <span>Gasto em ${esc(s.budget.month)}</span><span class="num">${usd(s.budget.spent_usd)} de ${usd(s.budget.limit_usd)} (${pct}%)</span>
          <span></span><div class="meter-bar${s.budget.warn ? " warn" : ""}"><i style="width:${pct}%"></i></div>
          <span>Teto mensal (US$)</span><input id="limIn" type="number" min="1" step="1" value="${s.budget.limit_usd}" />
        </div>
        <details class="adv"${s.settings.answer_url ? " open" : ""}><summary>Avançado: modelos e endereço das respostas</summary>
          <p class="muted">As respostas podem sair por um endereço compatível, como o 9Router, com chave própria. Vazio, usam a OpenAI.</p>
          <div class="budget-grid">
            <span>Modelo de transcrição</span><input id="mTr" value="${esc(s.settings.transcribe_model)}" spellcheck="false" />
            <span>Endereço das respostas</span><input id="aUrl" value="${esc(s.settings.answer_url)}" placeholder="OpenAI" spellcheck="false" />
            <span>Chave das respostas</span><span>${s.masked_answer_key ? `<span class="num">${esc(s.masked_answer_key)}</span> <button class="btn sm" type="button" id="aKeyDel">Remover</button>` : `<input id="aKeyIn" type="password" placeholder="opcional" autocomplete="off" />`}</span>
            <span>Modelo de respostas</span><input id="mAns" value="${esc(s.settings.answer_model)}" spellcheck="false" />
          </div>
        </details>
        <p class="muted">As demais preferências ficam em <button class="link" type="button" id="toPrefs">Preferências</button></p>
        ${s.budget.blocked ? `<p class="err-line">Teto atingido: as respostas e a transcrição pela OpenAI estão pausadas. <button class="btn sm" type="button" id="unlock">Liberar este mês</button></p>` : ""}
        ${msg ? `<p class="err-line">${esc(msg)}</p>` : ""}`;
      d.querySelector(".dfoot")!.innerHTML = `<button class="btn" type="button" data-x>Cancelar</button><button class="btn primary" type="button" id="oaSave">Salvar</button>`;
      d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
      $("#toPrefs", d).onclick = () => {
        d.close();
        hooks.openPrefs();
      };
      const del = d.querySelector<HTMLButtonElement>("#keyDel");
      if (del)
        del.onclick = async () => {
          const ok = await openNoticeDialog({
            title: "Remover chave da OpenAI",
            lead: "A chave sai deste computador. As respostas às perguntas param até você informar outra.",
            details: [],
            safeLabel: "Cancelar",
            actionLabel: "Remover",
            actionStyle: "danger",
          });
          if (!ok) return;
          await mapi.deleteOpenAiKey().catch((e) => showErr(e));
          hooks.toast("Chave da OpenAI removida.");
          await render();
        };
      const aDel = d.querySelector<HTMLButtonElement>("#aKeyDel");
      if (aDel)
        aDel.onclick = async () => {
          const ok = await openNoticeDialog({
            title: "Remover chave das respostas",
            lead: "A chave sai deste computador. As respostas param até você informar outra ou apagar o endereço próprio.",
            details: [],
            safeLabel: "Cancelar",
            actionLabel: "Remover",
            actionStyle: "danger",
          });
          if (!ok) return;
          await mapi.deleteAnswerKey().catch((e) => showErr(e));
          await render();
        };
      const un = d.querySelector<HTMLButtonElement>("#unlock");
      if (un) un.onclick = async () => (await mapi.unlockBudget().catch((e) => showErr(e)), (hooks.toast("Liberado até o fim do mês."), render()));
      $("#oaSave", d).onclick = async () => {
        try {
          // Endereço e modelos antes das chaves: cada chave é conferida no endereço salvo.
          const next = {
            ...s.settings,
            transcribe_model: $<HTMLInputElement>("#mTr", d).value.trim(),
            answer_model: $<HTMLInputElement>("#mAns", d).value.trim(),
            answer_url: $<HTMLInputElement>("#aUrl", d).value.trim(),
          };
          if (JSON.stringify(next) !== JSON.stringify(s.settings)) await mapi.setOpenAiSettings(next);
          const key = d.querySelector<HTMLInputElement>("#keyIn")?.value.trim();
          const answerKey = d.querySelector<HTMLInputElement>("#aKeyIn")?.value.trim();
          // Chave recusada não é salva e volta como erro.
          if (answerKey) {
            const r = await mapi.setAnswerKey(answerKey);
            if (r.key_warning) hooks.toast(`Chave das respostas salva, mas a conferência falhou: ${r.key_warning}`, "error");
          }
          const saved = key ? await mapi.setOpenAiKey(key) : null;
          if (saved?.key_warning) hooks.toast(`Chave salva, mas a conferência falhou: ${saved.key_warning}`, "error");
          const lim = Number($<HTMLInputElement>("#limIn", d).value);
          if (lim && lim !== s.budget.limit_usd) await mapi.setMonthlyLimit(lim);
          hooks.toast("Configurações da OpenAI salvas.");
          await render();
        } catch (e) {
          await render(errText(e));
        }
      };
    };
    await render();
    if (!d.open) d.showModal();
  }

  /** Preferências › Transcrição: microfone, quem transcreve ao vivo e o motor local. */
  async function openTranscription() {
    const d = dialog("transcDlg", "Transcrição");
    const sideOf = (e: EngineInfo) => {
      const job = openDownload(e.id);
      if (job) return job.state === "queued" ? "Na fila" : `<span class="num">${pctOf(job)}%</span>`;
      if (!e.available) return "";
      return e.downloaded ? "Baixado" : `<button class="link" type="button" data-dl="${e.id}">Baixar ${e.approx_mb} MB</button>`;
    };
    const offJobs = await onJobs((all, changed) => {
      jobs = all;
      if (!d.open) return;
      if (changed?.kind === "download_model" && !jobIsOpen(changed)) {
        if (changed.state === "done") hooks.toast("Motor de transcrição baixado.");
        void render(changed.state === "failed" ? `Não foi possível baixar: ${changed.error ?? ""}` : "");
      } else if (changed?.kind === "download_model") {
        const id = jobEngine(changed);
        const slot = d.querySelector<HTMLElement>(`[data-side="${id}"]`);
        const e = tinfo?.engines.find((x) => x.id === id);
        if (slot && e) slot.innerHTML = sideOf(e);
      }
    });
    d.addEventListener("close", () => offJobs(), { once: true });
    const render = async (msg = "") => {
      const [t] = await Promise.all([loadTinfo(), loadMic(), loadReady()]);
      if (!t) return showErr("Não foi possível ler as preferências de transcrição.");
      const st = t.settings;
      // Entre os locais, o primeiro desta versão é o recomendado, com ou sem chave da OpenAI.
      const local = t.engines.filter((e) => e.id !== "openai");
      const best = local.find((e) => e.available);
      const locals = local.map((e) => ({ ...e, recommended: e === best }));
      d.querySelector(".dbody")!.innerHTML = `
        <p class="dsub">Microfone</p>
        <div class="mic-line" id="micPref">${micPrefHtml()}</div>
        <p class="dsub">Ao vivo</p>
        <p class="muted">${ready?.engine === "parakeet" ? "Parakeet, neste computador: sem custo, e o áudio não sai daqui." : ready?.engine === "openai" ? "OpenAI, paga por minuto. Baixe o Parakeet para transcrever de graça neste computador." : "Nenhum motor pronto: as reuniões só são gravadas. Baixe o Parakeet para transcrever ao vivo."} <button class="link" type="button" id="toOpenAi">OpenAI e custos…</button></p>
        <p class="dsub">Motor local</p>
        ${engineChoices(locals, "loc", st.local_engine, sideOf)}
        <p class="dnote">O Parakeet acompanha a conversa ao vivo; o Whisper só transcreve depois. A velocidade é medida neste computador a cada transcrição.</p>
        <label class="check"><input type="checkbox" id="onlyOthers"${st.live_only_others ? " checked" : ""} /><span>Ao vivo, só a outra parte<small>Só muda algo com a OpenAI ao vivo: as suas falas ficam na gravação e são transcritas ao encerrar, e metade do áudio é cobrada.</small></span></label>
        ${msg ? `<p class="err-line">${esc(msg)}</p>` : ""}`;
      d.querySelector(".dfoot")!.innerHTML = `<button class="btn primary" type="button" data-x>Fechar</button>`;
      d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
      $("#toOpenAi", d).onclick = () => {
        d.close();
        void openOpenAi();
      };
      const save = async (next: typeof st) => {
        try {
          tinfo = await mapi.setTranscriptionSettings(next);
        } catch (e) {
          await render(errText(e));
          return false;
        }
        return true;
      };
      d.querySelectorAll<HTMLInputElement>("input[name=loc]").forEach((r) => {
        r.onchange = async () => {
          if (await save({ ...(tinfo?.settings ?? st), local_engine: r.value as LocalEngineId })) hooks.toast("Motor local trocado.");
        };
      });
      $<HTMLInputElement>("#onlyOthers", d).onchange = async (e) => {
        await save({ ...(tinfo?.settings ?? st), live_only_others: (e.target as HTMLInputElement).checked });
      };
      d.querySelectorAll<HTMLButtonElement>("[data-dl]").forEach((b) => {
        b.onclick = async (ev) => {
          ev.preventDefault();
          const e = locals.find((x) => x.id === b.dataset.dl)!;
          try {
            if (await offerDownload({ id: e.id as LocalEngineId, name: e.name, approx_mb: e.approx_mb })) await render();
          } catch (err) {
            await render(`Não foi possível baixar: ${errText(err)}`);
          }
        };
      });
    };
    await render();
    if (!d.open) d.showModal();
  }

  // ---------- ligações ----------
  const questionOf = (b: HTMLElement) => current?.questions.find((q) => q.id === b.dataset.id);
  const noteAt = () => (liveHere() && !snap.paused ? new Date().toISOString() : null);
  function toPage(kind: "text" | "todo", text: string, said: string) {
    editor!.append(note(kind, text, noteAt()));
    const d = current!;
    const ed = editor!;
    later("notes", async () => mapi.saveNotes(await ensureSaved(d), ed.get()), 0);
    hooks.toast(said);
  }
  const ACTIONS: Record<string, (b: HTMLElement) => unknown> = {
    open: (b) => openMeeting(b.dataset.mid!),
    new: () => openNewMeeting(),
    view: (b) => {
      view = b.dataset.v as View;
      applyChrome();
      renderList();
    },
    "clear-search": () => clearSearch(),
    rec: () => startRec(),
    pause: () => mapi.pauseLive(!snap.paused).catch(showErr),
    stop: () => stopRec(),
    mini: () => mapi.openPanel().catch(showErr),
    jump: (b) => jump(b.dataset.at!),
    mail: (b) => {
      const m = current!.summary;
      returnTo = { meetingId: m.id, title: titleOf(m) || "Sem título", mailId: b.dataset.id! };
      hooks.openMail(b.dataset.id!);
    },
    "cancel-job": (b) => mapi.cancelJob(b.dataset.id!).catch((e) => hooks.toast(`Não foi possível cancelar: ${errText(e)}`, "error")),
    retx: () => askRetranscribe(),
    "ata-ask": () => askMinutes(),
    "ata-edit": () => {
      editingMinutes = true;
      paintTop();
      document.getElementById("minutesText")?.focus();
    },
    "ata-done": async () => {
      await flushOne(current!.summary.id);
      editingMinutes = false;
      await reloadCurrent();
    },
    "ata-ok": async (b) => {
      const d = current!;
      const id = d.summary.id;
      (b as HTMLButtonElement).disabled = true;
      try {
        await mapi.saveMinutes(id, minutesDraft.get(id) ?? d.minutes!.draft, true);
        minutesDraft.delete(id);
        hooks.toast("Ata aprovada.");
        await reloadCurrent();
        void updateCounts();
      } catch (e) {
        (b as HTMLButtonElement).disabled = false;
        showErr(e);
      }
    },
    "q-copy": async (b) => {
      const ok = await navigator.clipboard.writeText(citationText(questionOf(b)!)).then(() => true, () => false);
      hooks.toast(ok ? "Copiado com a citação." : "Não foi possível copiar.");
    },
    "q-page": (b) => {
      const q = questionOf(b)!;
      const s = q.sources[0];
      toPage("text", `${q.excerpt} ${plain(q.answer ?? "")}${s ? ` (${s.title}, ${s.locator}; não revisado)` : ""}`, "Está na página, junto das anotações.");
    },
    "q-todo": (b) => toPage("todo", `Responder: ${questionOf(b)!.excerpt}`, "Virou tarefa na página."),
    "q-deep": (b) => deepen(questionOf(b)!),
    "q-done": async (b) => {
      await mapi.setQuestionState(b.dataset.id!, "respondida").catch(showErr);
      await reloadCurrent();
      void updateCounts();
    },
    "q-mail": (b) => {
      const q = questionOf(b)!;
      // A pergunta só muda de estado depois que o e-mail for enviado; cancelar não a tira das pendentes.
      hooks.openDraft(questionDraft(current!, q), async () => {
        await mapi.setQuestionState(q.id, "virou_email").catch(showErr);
        await reloadCurrent();
        void updateCounts();
      });
    },
  };
  document.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest?.<HTMLElement>("[data-act]");
    if (b && !(b as HTMLButtonElement).disabled) void ACTIONS[b.dataset.act!]?.(b);
  });
  viewEl.addEventListener("keydown", (e) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>("tr[data-mid]");
    if (row && e.key === "Enter") void openMeeting(row.dataset.mid!);
  });
  document.querySelectorAll<HTMLButtonElement>("[data-meetings]").forEach((b) => {
    b.onclick = () => void enter(b.dataset.meetings as "all" | "pending");
  });
  $("#liveNavBtn").onclick = () => {
    if (snap.meeting_id) void openMeeting(snap.meeting_id);
  };
  $("#crumbHome").onclick = () => backToList();
  $("#peekBtn").onclick = () => {
    peekOpen = !peekOpen;
    paintPeek();
  };
  $("#tabPerguntas").onclick = () => setTab("perguntas");
  $("#tabConversa").onclick = () => setTab("conversa");
  $("#moreBtn").onclick = () => {
    const m = current!.summary;
    const here = liveHere();
    openMenu($("#moreBtn"), [
      ...(m.recorded && !here
        ? [
            { label: "Continuar gravando", disabled: isLive(), run: () => void resume(m.id) },
            { label: "Transcrever de novo…", disabled: Boolean(openJobFor(m.id)), run: () => void askRetranscribe() },
            null,
          ]
        : []),
      { label: "Excluir esta reunião…", danger: true, disabled: here, run: () => void deleteCurrent() },
    ]);
  };
  $("#statJob").onclick = () => openQueue();
  $("#demoNote").hidden = !isDemo;
  window.setInterval(() => {
    if (!isLive()) return;
    const text = liveClock();
    document.querySelectorAll("[data-liveclock]").forEach((el) => (el.textContent = text));
  }, 1000);

  void mapi.onLive(onLive);
  void mapi.onLiveState(syncLive);
  void mapi.getLiveState().then(syncLive);
  // Anotação feita na janelinha: entra na página aberta, que a guarda junto com o resto.
  void mapi.onNoteAdded(({ meeting_id, block }) => {
    if (current?.summary.id !== meeting_id || !editor) return;
    editor.append(block);
    const d = current;
    const ed = editor;
    later("notes", async () => mapi.saveNotes(await ensureSaved(d), ed.get()), 0);
  });
  void onJobs(onJobChange);
  void loadTinfo();
  void updateCounts();

  /** Enfeita o e-mail aberto: volta à reunião de origem e lista as reuniões com o mesmo cliente. */
  async function decorateMail(mailId: string, fromEmail: string) {
    if (returnTo && returnTo.mailId !== mailId) returnTo = null;
    const readEl = $("#read");
    const inner = () => (state.selectedMessageId === mailId ? readEl.querySelector<HTMLElement>(".read-inner") : null);
    const back = returnTo;
    if (back && inner()) {
      const crumb = document.createElement("button");
      crumb.type = "button";
      crumb.className = "btn back-to";
      crumb.innerHTML = `${icon("i-back")}Voltar à reunião “${esc(back.title)}”`;
      crumb.onclick = () => {
        returnTo = null;
        void openMeeting(back.meetingId);
      };
      inner()!.prepend(crumb);
    }
    const meets = await mapi.listMeetingsForEmail(fromEmail).catch(() => []);
    const host = inner();
    if (!host || !meets.length || host.querySelector(".mail-meets")) return;
    const box = document.createElement("div");
    box.className = "mail-meets";
    box.innerHTML = `<h4>Reuniões com este cliente</h4><ul class="lines">${meets
      .map(
        (m) =>
          `<li><button type="button" class="line-btn" data-jump-meet="${esc(m.id)}"><span>${esc(titleOf(m) || "Sem título")}<small>${esc(PNAME[m.platform])}</small></span><span class="num">${ddmm(m.started_at)}</span></button></li>`,
      )
      .join("")}</ul>`;
    box.querySelectorAll<HTMLButtonElement>("[data-jump-meet]").forEach((b) => {
      b.onclick = () => void openMeeting(b.dataset.jumpMeet!);
    });
    host.appendChild(box);
  }


  return {
    isActive: () => active,
    isMeetingOpen: () => mode() === "meeting",
    decorateMail: (id: string, from: string) => void decorateMail(id, from),
    flush,
    enter,
    leave,
    setSearch: (q: string) => {
      search = q;
      if (mode() === "meeting") void enter("all");
      else if (mode() === "meetings") void refresh();
    },
    clearSearch,
    move,
    deleteCurrent: () => void deleteCurrent(),
    openNewMeeting: (m?: MeetingMode) => void openNewMeeting(m),
    /** "Abrir a página", na janelinha. */
    openMeeting: (id: string) => void openMeeting(id),
    openQueue,
    openNorms: () => void openNorms(),
    openTraining: () => void openTraining(),
    openOpenAi: () => void openOpenAi(),
    openTranscription: () => void openTranscription(),
  };
}

function hostOf(url: string): string {
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch {
    return url;
  }
}

function defaultMinutes(d: MeetingDetail): string {
  const m = d.summary;
  const people = d.participants.map((p) => p.name).join(", ");
  const qs = d.questions.map((q) => `- ${q.excerpt}${q.answer ? `\n  Resposta sugerida: ${q.answer}` : "\n  Pendente de resposta."}`).join("\n");
  return `Reunião: ${titleOf(m) || "Sem título"}\nCliente: ${m.client_name}\nData: ${new Date(m.started_at).toLocaleString("pt-BR")}\nParticipantes: ${people}\n\nPerguntas do cliente:\n${qs || "- Nenhuma."}\n\nPendências:\n- `;
}

function questionDraft(d: MeetingDetail, q: MeetingQuestion): Draft {
  const to = d.participants.find((p) => p.email)?.email ?? "";
  const date = new Date(d.summary.started_at).toLocaleDateString("pt-BR");
  const refs = q.sources.map((s) => `- ${s.title}, ${s.locator}: ${s.source_url}`).join("\n");
  const body = `Olá,\n\nNa reunião de ${date} você perguntou:\n"${q.excerpt}"\n\n${
    q.answer ? `${q.answer.replace(/\s*\[\d+\]/g, "")}\n\nFundamento:\n${refs}` : "[Escreva a resposta aqui.]"
  }\n\nAtenciosamente,`;
  // Sai pela conta em que o cliente escreveu por último, quando houver e-mail ligado.
  return { to, subject: `Sua pergunta na reunião de ${date}`, body, account_id: d.related_emails[0]?.account_id };
}
