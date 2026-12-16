import {
  citationText,
  isDemo,
  jobIsOpen,
  jobPosition,
  meetingsApi as mapi,
  onJobs,
  type CreateMeetingInput,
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
import { openNoticeDialog } from "./noticeDialog";
import { hideErrorToast } from "./toast";

export interface MeetingsHooks {
  /** Entrou na seção: limpar a seleção de e-mail e desativar as ações de e-mail. */
  onEnter: () => void;
  /** Saiu da seção para abrir um e-mail ligado. */
  openMail: (messageId: string) => void;
  /** Abre o compositor com rascunho (nunca envia). `onSent` roda só se o diretor enviar. */
  openDraft: (draft: Draft, onSent: () => Promise<void>) => void;
  /** Aviso curto; com `"error"` fica na tela, acima dos modais, até o usuário fechar. */
  toast: (text: string, kind?: "info" | "error") => void;
  /** Erro que precisa de atenção: mesma janela de alerta usada nos e-mails. */
  alert: (title: string, text: string) => void;
  openPrefs: () => void;
}

type Step = "preparar" | "gravar" | "revisar";
type Screen = "list" | "meeting";
/** Reunião nova, ainda no Preparar: nada foi gravado nem criado no banco. */
interface NewDraft {
  client: string;
  title: string;
  mode: MeetingMode;
  notice: string;
  detected: Platform | null;
  busy: boolean;
}

const PNAME: Record<Platform, string> = {
  meet: "Google Meet", teams: "Microsoft Teams", zoom: "Zoom", whatsapp: "WhatsApp", presencial: "Presencial", outra: "Chamada",
};

const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => root.querySelector(sel) as T;
const hhmm = (iso: string) => new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
const ddmm = (iso: string) => new Date(iso).toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" });
const dayKey = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
const plural = (n: number, one: string, many = `${one}s`) => (n === 1 ? one : many);
/** Duração real: segundos abaixo de 1 min (uma queda em 3 s não vira "1 min"). */
export const formatDuration = (startedIso: string, endedIso: string): string => {
  const s = Math.max(0, Math.round((new Date(endedIso).getTime() - new Date(startedIso).getTime()) / 1000));
  if (s < 60) return `${s} s`;
  const min = Math.round(s / 60);
  return min < 60 ? `${min} min` : `${Math.floor(min / 60)} h ${String(min % 60).padStart(2, "0")} min`;
};
const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
const icon = (id: string) => `<svg class="i" aria-hidden="true"><use href="#${id}"/></svg>`;
const mark = (p: Platform) => `<span class="mark" title="${PNAME[p]}"><svg aria-hidden="true"><use href="#p-${p}"/></svg></span>`;
const isTranscribe = (j: Job) => j.kind === "transcribe_recording" || j.kind === "transcribe_director";
type Draft = { to: string; subject: string; body: string; account_id?: string };

export function setupMeetings(hooks: MeetingsHooks) {
  let active = false;
  let screen: Screen = "list";
  let filter: "all" | "pending" = "all";
  let search = "";
  let list: MeetingSummary[] = [];
  let allCount = 0;
  /** Fila de trabalhos (transcrição da gravação, download do modelo), sempre atual. */
  let jobs: Job[] = [];
  /** Motores e preferências de transcrição (nomes dos motores na fila e no andamento). */
  let tinfo: TranscriptionInfo | null = null;

  // tela da reunião
  let current: MeetingDetail | null = null;
  let draft: NewDraft | null = null;
  let step: Step = "preparar";
  /** O carimbo "Gravada" bate uma vez, ao encerrar. */
  let stampFor: string | null = null;
  let txSearch = "";
  let editingMinutes = false;
  /** Texto da ata ainda não salvo, por reunião: sobrevive a troca de etapa e a redesenhos. */
  const minutesDraft = new Map<string, string>();
  const autosaveTimers = new Map<string, number>();
  /** Reunião de onde o diretor pulou para um e-mail: permite voltar a ela. */
  let returnTo: { meetingId: string; title: string; mailId: string } | null = null;
  const showErr = (e: unknown) => hooks.alert("Não foi possível concluir", errText(e));

  // estado ao vivo
  let liveId: string | null = null;
  let livePaused = false;
  /** Só grava (sem chave ou sem ao vivo): o motor local transcreve ao encerrar. */
  let liveRecordOnly = false;
  let liveStart = 0;
  // Tempo pausado não conta no relógio; "Encerrando" vale do clique até o fim chegar.
  let pausedMs = 0;
  let pausedAt = 0;
  let liveStopping = false;
  let livePartial = "";
  let budgetWarned = false;
  /** Encerrar armado: o 1º clique mostra "Confirmar" por 3 s; o 2º encerra. */
  let armedUntil = 0;

  const bodyEl = $("#body");
  const rowsEl = $("#rows");
  const viewEl = $("#meetView");
  const seg = $("#stepSeg");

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
  const localReady = () => Boolean(tinfo?.engines.some((e) => e.id !== "openai" && e.downloaded));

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
    `<span class="muted">Baixando o ${esc(engineName(jobEngine(job)))}: <span class="num">${pctOf(job)}%</span></span>`;
  const readyHtml = () => {
    if (!ready?.message) return "";
    const job = openDownload();
    const dl = ready.download;
    const acts = [
      job
        ? downloadingHtml(job)
        : dl
          ? `<button class="btn" type="button" data-ready="download">Baixar o ${esc(dl.name)} (${dl.approx_mb} MB)</button>`
          : "",
      ready.no_credits
        ? `<button class="link" type="button" data-ready="credits"${checkingCredits ? " disabled" : ""}>${checkingCredits ? "Conferindo…" : "Conferir os créditos de novo"}</button>`
        : "",
    ].filter(Boolean);
    return `<p class="${ready.outcome === "none" ? "warn-line" : "notice-line"}" role="status">${esc(ready.message)}</p>${acts.length ? `<div class="acts">${acts.join("")}</div>` : ""}`;
  };
  function paintReady() {
    const el = document.getElementById("readyLine");
    if (el) el.innerHTML = readyHtml();
  }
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
  /** De 0 a 100, em decibéis: fala baixa já aparece e fala alta não estoura. */
  const loud = (rms: number) => (rms > 0 ? Math.round(Math.max(6, Math.min(100, ((20 * Math.log10(rms) + 50) / 45) * 100))) : 0);
  const channelHtml = (id: "mic" | "computer", name: string, silent: string) => {
    const s = sound!;
    const state = s[id]
      ? `<span class="ok-line">${icon("i-check")}Com som</span>`
      : `<span class="${s.on ? "muted" : "warn-line"}">${s.on ? "Sem som ainda" : silent}</span>`;
    return `<div class="level"><span>${name}</span><span class="meter"><i data-level="${id}" style="width:${loud(s.level[id] ?? 0)}%"></i></span>${state}</div>`;
  };
  const soundHtml = () => {
    const hint = !sound
      ? "Confira se a gravação está ouvindo você."
      : !sound.on
        ? "Teste encerrado."
        : sound.level.computer === null
          ? "Fale algo."
          : "Fale algo e toque um som no computador.";
    return `<div class="opt"><span>Som</span><span class="muted">${hint}</span><button class="link" type="button" data-sound="${sound?.on ? "stop" : "start"}">${sound?.on ? "Parar" : sound ? "Testar de novo" : "Testar"}</button></div>${
      sound
        ? `<div class="levels" role="status">${channelHtml("mic", "Microfone", "Sem som. Fale mais perto ou troque o microfone.")}${sound.level.computer === null ? "" : channelHtml("computer", "Computador", "Sem som. Confira a saída de áudio do Windows.")}</div>`
        : ""
    }`;
  };
  function paintSound() {
    const el = document.getElementById("soundLine");
    if (el) el.innerHTML = soundHtml();
  }
  async function startSound() {
    const remote = draft?.mode === "remota";
    sound = { on: true, level: { mic: 0, computer: remote ? 0 : null, done: false }, mic: false, computer: false };
    paintSound();
    try {
      await mapi.startSoundTest(remote ? "remota" : "presencial");
    } catch (e) {
      dropSound();
      hooks.toast(`Não foi possível testar o som: ${errText(e)}`, "error");
    }
  }
  /** Sair da tela, trocar o lugar da reunião ou o microfone encerra o teste. */
  function dropSound() {
    if (sound?.on) void mapi.stopSoundTest().catch(() => {});
    sound = null;
    paintSound();
  }
  void mapi.onSoundLevel((l) => {
    if (!sound?.on) return;
    if (!document.getElementById("soundLine")) return dropSound();
    const before = `${sound.mic} ${sound.computer}`;
    sound.level = l;
    sound.mic ||= l.mic > 0;
    sound.computer ||= (l.computer ?? 0) > 0;
    sound.on = !l.done;
    // Só o medidor muda a cada instante; o resto, quando um canal começa a captar ou no fim.
    if (l.done || before !== `${sound.mic} ${sound.computer}`) return paintSound();
    for (const id of ["mic", "computer"] as const) {
      const bar = document.querySelector<HTMLElement>(`#soundLine [data-level="${id}"]`);
      if (bar) bar.style.width = `${loud(l[id] ?? 0)}%`;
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
    if (!n || filter !== "all" || search) return "";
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
  const micLineHtml = () =>
    !mic
      ? ""
      : `<div class="opt"><span>Microfone</span><span class="mic-name">${esc(mic.in_use ?? "Nenhum")}</span><button class="link" type="button" data-mic-change>Trocar…</button></div>${
          mic.warning ? `<p class="warn-line" role="alert">${esc(mic.warning)}</p>` : ""
        }`;
  const micPrefHtml = () => {
    if (!mic) return `<p class="muted">Não foi possível listar os microfones.</p>`;
    const lost = mic.chosen && !mic.chosen_connected ? mic.chosen : null;
    const opts = mic.devices.map((d) => `<option value="${esc(d.id ?? "")}"${(mic!.chosen?.id ?? null) === d.id ? " selected" : ""}>${esc(d.name)}</option>`);
    if (lost) opts.push(`<option value="${esc(lost.id)}" selected disabled>${esc(lost.name)} (desconectado)</option>`);
    return `<select id="micSel" aria-label="Microfone">${opts.join("")}</select>${mic.warning ? `<p class="warn-line" role="alert">${esc(mic.warning)}</p>` : ""}`;
  };
  /** Redesenha só os trechos do microfone: o que está sendo digitado na tela não se perde. */
  function paintMic() {
    const line = document.getElementById("micLine");
    if (line) line.innerHTML = micLineHtml();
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
    if (document.hasFocus() && (document.getElementById("micLine") || document.querySelector("dialog[open] #micPref"))) void loadMic();
  }, 3000);

  // ---------- modo e cromo ----------
  type Mode = "mail" | "meetings" | "meeting";
  const mode = (): Mode => (!active ? "mail" : screen === "meeting" ? "meeting" : "meetings");

  function setNavCurrent() {
    document.querySelectorAll<HTMLButtonElement>("[data-meetings]").forEach((b) => {
      if (active && b.dataset.meetings === (screen === "meeting" ? "all" : filter)) b.setAttribute("aria-current", "true");
      else b.removeAttribute("aria-current");
    });
  }

  /** Troca tudo o que é da seção: barra de ferramentas, cabeçalho da lista, busca e títulos. */
  function applyChrome() {
    const m = mode();
    bodyEl.classList.toggle("mode-mail", m === "mail");
    bodyEl.classList.toggle("mode-meetings", m === "meetings");
    bodyEl.classList.toggle("mode-meeting", m === "meeting");
    viewEl.hidden = m !== "meeting";
    $("#mailHead").hidden = m !== "mail";
    document.querySelectorAll<HTMLElement>("#toolbar [data-view]").forEach((el) => {
      el.hidden = !el.dataset.view!.split(" ").includes(m);
    });
    const q = $<HTMLInputElement>("#q");
    q.placeholder = m === "mail" ? "Buscar nas contas" : "Buscar nas reuniões";
    q.setAttribute("aria-label", m === "mail" ? "Buscar e-mails" : "Buscar reuniões");
    if (m !== "meeting") q.value = m === "mail" ? state.search : search;
    rowsEl.setAttribute("aria-label", m === "mail" ? "E-mails" : "Reuniões");
    $("section.list").setAttribute("aria-label", m === "mail" ? "Caixa de entrada" : "Reuniões");
    $("#secMail").setAttribute("aria-pressed", String(m === "mail"));
    $("#secMeet").setAttribute("aria-pressed", String(m !== "mail"));
    document.querySelectorAll<HTMLButtonElement>('[data-action="sort-date"], [data-action="sort-sender"]').forEach((b) => {
      b.disabled = m !== "mail";
    });
    const del = document.querySelector<HTMLButtonElement>('[data-action="meet-delete"]');
    if (del) del.disabled = !(m === "meeting" && current && current.summary.id !== liveId);
    if (m !== "mail") {
      const where = m === "meeting" ? meetingTitle() : filter === "pending" ? "Perguntas pendentes" : "Reuniões";
      $("#winTitle").textContent = where;
      $("main.window").setAttribute("aria-label", `Pauta — ${where}`);
      document.title = `Pauta — ${where}`;
      $("#stat").textContent = `${allCount} ${plural(allCount, "reunião", "reuniões")}`;
    } else {
      $("main.window").setAttribute("aria-label", "Pauta — Entrada");
      document.title = "Pauta — Entrada";
    }
    setNavCurrent();
    renderSegment();
  }

  const meetingTitle = () =>
    current ? current.summary.client_name || current.summary.title : draft?.client.trim() || "Nova gravação";

  async function enter(f: "all" | "pending") {
    active = true;
    screen = "list";
    draft = null;
    state.view = "meetings";
    filter = f;
    hooks.onEnter();
    applyChrome();
    await refresh();
  }

  function leave() {
    if (!active) return;
    active = false;
    state.view = "mail";
    applyChrome();
  }

  // ---------- lista ----------
  async function refresh() {
    try {
      list = await mapi.listMeetings(search, filter === "pending");
    } catch (e) {
      list = [];
      showErr(e);
    }
    await updateCounts(filter === "all" && !search ? list : undefined);
    if (active && screen === "list") renderList();
    if (active) applyChrome();
    if (active) void loadPending();
  }

  async function updateCounts(known?: MeetingSummary[]) {
    try {
      const all = known ?? (await mapi.listMeetings("", false));
      allCount = all.length;
      const pend = all.reduce((n, m) => n + m.pending_questions, 0);
      $("#meetPendCount").textContent = pend ? String(pend) : "";
      if (active) $("#stat").textContent = `${allCount} ${plural(allCount, "reunião", "reuniões")}`;
    } catch {
      /* contagem é só informativa */
    }
  }

  /** Um estado só por linha, o mais importante. */
  function stateOf(m: MeetingSummary) {
    if (m.id === liveId) {
      return `<span class="st rec"><span class="live${livePaused ? " paused" : ""}" aria-hidden="true"></span>${liveStateLabel()} <span class="num" data-liveclock>${liveClock()}</span></span>`;
    }
    const j = jobs.find((x) => x.meeting_id === m.id && isTranscribe(x) && jobIsOpen(x));
    if (j) return `<span class="st">${j.state === "queued" ? "Na fila para transcrever" : `Transcrevendo <span class="num">${pctOf(j)}%</span>`}</span>`;
    if (m.pending_questions > 0) return `<span class="st warn">${m.pending_questions} ${plural(m.pending_questions, "pergunta")}</span>`;
    if (m.minutes_approved) return `<span class="st ok">${icon("i-check")}Ata aprovada</span>`;
    return `<span class="st"></span>`;
  }

  function renderList() {
    const today = dayKey(new Date());
    const groups: [string, MeetingSummary[]][] = [
      ["Hoje", []],
      ["Próximas", []],
      ["Anteriores", []],
    ];
    for (const m of list) {
      const k = dayKey(new Date(m.started_at));
      groups[k === today ? 0 : k > today ? 1 : 2][1].push(m);
    }
    // Próximas: a mais perto primeiro.
    groups[1][1].sort((a, b) => a.started_at.localeCompare(b.started_at));
    const html = groups
      .filter(([, l]) => l.length)
      .map(
        ([title, l], gi) =>
          `<div class="group">${title}</div>${l
            .map(
              (m) => `<button type="button" class="row meet-row" data-mid="${esc(m.id)}">${mark(m.platform)}
                <span class="cli">${esc(m.client_name || "Sem cliente")}</span>
                <span class="subj">${esc(m.title)}</span>
                ${stateOf(m)}
                <span class="when num">${gi === 0 ? hhmm(m.started_at) : `${ddmm(m.started_at)} ${hhmm(m.started_at)}`}</span></button>`,
            )
            .join("")}`,
      )
      .join("");
    rowsEl.innerHTML =
      `<div id="pendBar">${pendingHtml()}</div>` +
      (html ||
        (search
          ? `<div class="empty"><strong>Nada para “${esc(search)}”</strong><button class="btn" type="button" id="meetClearSearch">Limpar busca</button></div>`
          : `<p class="empty-line">${filter === "pending" ? "Nenhuma pergunta pendente." : "Nenhuma reunião. Comece uma em Nova gravação."}</p>`));
    const clr = document.getElementById("meetClearSearch");
    if (clr) clr.onclick = () => clearSearch();
    rowsEl.querySelectorAll<HTMLElement>("[data-mid]").forEach((row) => {
      row.onclick = () => void openMeeting(row.dataset.mid!);
    });
  }

  /** Teclado (j/k, setas): anda o foco pelas linhas da lista. */
  function move(delta: number) {
    if (mode() !== "meetings") return;
    const rows = [...rowsEl.querySelectorAll<HTMLButtonElement>("[data-mid]")];
    if (!rows.length) return;
    const i = rows.indexOf(document.activeElement as HTMLButtonElement);
    const next = i === -1 ? (delta > 0 ? 0 : rows.length - 1) : Math.max(0, Math.min(rows.length - 1, i + delta));
    rows[next].focus();
    rows[next].scrollIntoView({ block: "nearest" });
  }

  function clearSearch() {
    search = "";
    if (active && screen === "list") {
      $<HTMLInputElement>("#q").value = "";
      void refresh();
    }
  }

  // ---------- tela da reunião ----------
  async function openMeeting(id: string, want?: Step) {
    let d: MeetingDetail;
    try {
      d = await mapi.getMeeting(id);
    } catch (e) {
      showErr(e);
      return;
    }
    if (!active) {
      active = true;
      state.view = "meetings";
      hooks.onEnter();
    }
    current = d;
    draft = null;
    screen = "meeting";
    txSearch = "";
    editingMinutes = false;
    step = want ?? (d.summary.id === liveId ? "gravar" : d.summary.ended_at ? "revisar" : "preparar");
    if (step === "gravar" && d.summary.id !== liveId && !d.summary.ended_at) step = "preparar";
    applyChrome();
    renderMeeting();
    viewEl.scrollTop = 0;
  }

  async function reloadCurrent() {
    if (!current) return;
    try {
      current = await mapi.getMeeting(current.summary.id);
    } catch {
      return;
    }
    if (mode() === "meeting") renderMeeting();
  }

  function backToList() {
    screen = "list";
    current = null;
    draft = null;
    applyChrome();
    void refresh();
  }

  /** Até onde a reunião chegou: etapas futuras ficam desabilitadas. */
  function reached(): number {
    if (!current) return 0;
    if (current.summary.id === liveId) return 1;
    return current.summary.ended_at ? 2 : 0;
  }

  function renderSegment() {
    const r = reached();
    const isLive = Boolean(current && current.summary.id === liveId);
    seg.querySelectorAll<HTMLButtonElement>("[data-step]").forEach((b, i) => {
      b.setAttribute("aria-pressed", String(b.dataset.step === step));
      b.disabled = i > r;
    });
    const dot = seg.querySelector<HTMLElement>(".live")!;
    dot.hidden = !isLive;
    dot.classList.toggle("paused", livePaused);
  }

  function renderMeeting() {
    if (mode() !== "meeting") return;
    renderSegment();
    const keep = viewEl.scrollTop;
    const txEl = document.getElementById("liveTx");
    const stick = !txEl || txEl.scrollTop + txEl.clientHeight >= txEl.scrollHeight - 8;
    viewEl.innerHTML = `<div class="meet-in">${head()}${step === "preparar" ? preparar() : step === "gravar" ? gravar() : revisar()}</div>`;
    viewEl.scrollTop = keep;
    const tx = document.getElementById("liveTx");
    if (tx && stick) tx.scrollTop = tx.scrollHeight;
    bindMeeting();
  }

  function head() {
    if (!current) {
      const d = draft!;
      return `<div class="mhead"><div class="tx">
        <h2><input class="title-input" id="newTitle" placeholder="Assunto" aria-label="Assunto" value="${esc(d.title)}" /></h2>
        <p class="meta"><input class="client-input" id="newClient" placeholder="Cliente" aria-label="Cliente" value="${esc(d.client)}" /></p></div></div>`;
    }
    const m = current.summary;
    const showStamp = step === "revisar" && Boolean(m.ended_at);
    const press = showStamp && stampFor === m.id;
    if (press) stampFor = null;
    const sep = `<span class="dotsep" aria-hidden="true">·</span>`;
    return `<div class="mhead"><div class="tx">
        <h2><button type="button" class="title-edit" id="titleEdit" title="Clique para renomear">${esc(m.title)}</button></h2>
        <p class="meta">${mark(m.platform)}<span>${esc(m.client_name || "Sem cliente")}</span>${sep}<span>${PNAME[m.platform]}</span>${sep}<span class="num">${ddmm(m.started_at)} ${hhmm(m.started_at)}</span></p>
        ${m.end_reason ? `<p class="end-reason" role="note">Interrompida: ${esc(m.end_reason)}</p>` : ""}
      </div>${
        showStamp
          ? `<div class="stamp${m.end_reason ? " interrupted" : ""}${press ? " press" : ""}" aria-label="${m.end_reason ? "Interrompida" : "Gravada"} às ${hhmm(m.started_at)}">${m.end_reason ? "Interrompida" : "Gravada"}<b class="num">${hhmm(m.started_at)}</b>${new Date(m.started_at).toLocaleDateString("pt-BR")} · ${formatDuration(m.started_at, m.ended_at!)}</div>`
          : ""
      }</div>`;
  }

  // ----- Preparar -----
  function preparar() {
    if (!current) {
      const d = draft!;
      return `<div class="narrow"><div class="start">
        <div class="opt"><span>Onde</span><div class="seg" role="group" aria-label="Onde é a reunião">
          <button type="button" data-where="presencial" aria-pressed="${d.mode === "presencial"}">Na sala</button>
          <button type="button" data-where="remota" aria-pressed="${d.mode === "remota"}">Chamada neste PC</button></div>
          <span class="muted">${d.mode === "presencial" ? "Só o microfone grava." : d.detected ? `${PNAME[d.detected]} detectado.` : "Microfone e som do computador em canais separados."}</span></div>
        <div class="mic-line" id="micLine">${micLineHtml()}</div>
        <div class="sound-line" id="soundLine">${soundHtml()}</div>
        <div class="ready-line" id="readyLine">${readyHtml()}</div>
        <p class="notice-line">Avise os participantes que a reunião será gravada (LGPD). ${esc(d.notice)}</p>
        <div><button class="btn primary" type="button" id="startRec"${d.busy ? " disabled" : ""}>${icon("i-mic")}Gravar</button></div>
      </div></div>`;
    }
    const m = current.summary;
    const people = current.participants.map((p) => p.name).filter(Boolean);
    const mails = current.related_emails;
    return `<div class="narrow">
      <div class="sec"><h3>Escopo</h3><p>${esc(m.scope || "Sem escopo registrado.")}</p>${people.length ? `<p class="muted with">Com ${esc(people.join(", "))}.</p>` : ""}</div>
      ${
        mails.length
          ? `<div class="sec"><h3>E-mails do cliente <span class="count">${mails.length}</span></h3><ul class="lines">${mails
              .map((e) => `<li><button type="button" class="line-btn" data-jump-mail="${esc(e.id)}"><span>${esc(e.subject)}<small>${esc(e.from_name || e.from_email)}</small></span><span class="num">${ddmm(e.date_iso)}</span></button></li>`)
              .join("")}</ul></div>`
          : ""
      }
    </div>`;
  }

  // ----- Gravar -----
  function liveStateText() {
    if (liveStopping) return "Encerrando…";
    if (livePaused) return "Pausada";
    return liveRecordOnly ? "Só gravando" : "Transcrevendo ao vivo";
  }

  function liveButtons(small = false) {
    const off = liveStopping ? " disabled" : "";
    const armed = Date.now() < armedUntil;
    const sm = small ? " sm" : "";
    return `<button class="btn${sm}" type="button" data-live-pause${off}>${icon(livePaused ? "i-play" : "i-pause")}${livePaused ? "Retomar" : "Pausar"}</button>
      <button class="btn danger${sm}${armed ? " armed" : ""}" type="button" data-live-stop${off}>${icon("i-stop")}${armed ? "Confirmar" : "Encerrar"}</button>`;
  }

  function gravar() {
    const m = current!.summary;
    if (m.id !== liveId) return `<p class="empty-line">Gravação encerrada.</p>`;
    const turns = current!.turns;
    const qs = current!.questions.slice().reverse();
    return `<div class="recbar"><span class="live${livePaused ? " paused" : ""}" aria-hidden="true"></span><span class="clock num" role="timer" data-liveclock>${liveClock()}</span>
        <span class="st">${liveStateText()}</span>${liveButtons()}</div>
      <div class="cols">
        <div class="sec"><h3>Transcrição</h3><div class="tx scroll" id="liveTx">${
          liveRecordOnly
            ? `<p class="empty-line">Só o áudio é gravado. ${localReady() ? "O motor local transcreve ao encerrar." : "Depois, transcreva a gravação pela lista de reuniões."}</p>`
            : turns.length || livePartial
              ? turns.map((t) => turnHtml(t)).join("") + (livePartial ? `<div class="turn partial"><span class="tm"></span><span class="who"></span><span>${esc(livePartial)}</span></div>` : "")
              : `<p class="empty-line">Aguardando a primeira fala…</p>`
        }</div></div>
        <div class="sec"><h3>Perguntas do cliente <span class="count">${qs.length || ""}</span></h3>${
          qs.length
            ? qs.map((q) => qaHtml(q, q.answer ? `<button class="link" type="button" data-copy="${esc(q.id)}">Copiar com citação</button>` : "")).join("")
            : `<p class="empty-line">${liveRecordOnly ? "Sem detecção sem a transcrição ao vivo." : "Aparecem aqui quando o cliente perguntar."}</p>`
        }</div>
      </div>`;
  }

  /** Tempo da fala desde o início da reunião (mm:ss, ou h:mm:ss); sem reunião, a hora. */
  function since(iso: string) {
    if (!current) return hhmm(iso);
    const s = Math.max(0, Math.round((Date.parse(iso) - Date.parse(current.summary.started_at)) / 1000));
    const two = (n: number) => String(n).padStart(2, "0");
    const h = Math.floor(s / 3600);
    return h ? `${h}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${two(Math.floor(s / 60))}:${two(s % 60)}`;
  }

  function turnHtml(t: MeetingTurn, hl: (s: string) => string = esc) {
    const other = t.origin === "outros";
    return `<div class="turn${other ? " other" : ""}"><span class="tm" title="${hhmm(t.at_iso)}">${since(t.at_iso)}</span><span class="who">${other ? "Cliente" : "Eu"}</span><span>${hl(t.text)}</span></div>`;
  }

  function qaHtml(q: MeetingQuestion, acts: string) {
    return `<div class="qa"><p class="qq"><span class="tm" title="${hhmm(q.at_iso)}">${since(q.at_iso)}</span>${esc(q.excerpt)}</p>${
      q.answer
        ? `<p class="ans">${esc(q.answer)}</p>${q.sources
            .map((s) => `<div class="cite"><span class="ref">${esc(s.title)} · ${esc(s.locator)} · ${esc(hostOf(s.source_url))}</span><q>${esc(s.excerpt)}</q></div>`)
            .join("")}`
        : `<p class="ans muted">Sem resposta com fonte: nenhuma norma conferida sustenta esta pergunta.</p>`
    }<div class="foot">${q.answer ? `<span class="seal">Não revisado</span>` : "<span></span>"}<span class="acts">${acts}</span></div></div>`;
  }

  // ----- Revisar -----
  function openJobFor(id: string) {
    return jobs.find((j) => j.meeting_id === id && isTranscribe(j) && jobIsOpen(j)) ?? null;
  }

  function lastEngineFor(id: string) {
    const done = jobs.filter((j) => j.meeting_id === id && j.kind === "transcribe_recording" && j.state === "done" && j.arg);
    return done.length ? engineName(done[done.length - 1].arg) : "";
  }

  function revisar() {
    const d = current!;
    const m = d.summary;
    const job = openJobFor(m.id);
    const eng = lastEngineFor(m.id);
    const pend = d.questions.filter((q) => q.state === "pendente");
    const unsaved = minutesDraft.get(m.id);
    const text = unsaved ?? d.minutes?.draft ?? defaultMinutes(d);
    const approved = Boolean(d.minutes?.approved) && unsaved === undefined;
    const noTurns = d.turns.length === 0;
    return `<div class="cols">
      <div class="sec">
        <h3>Transcrição <span class="count">${d.turns.length} ${plural(d.turns.length, "fala")}${eng ? ` · ${esc(eng)}` : ""}</span><span class="grow"></span>
          <button class="link" type="button" id="reTx"${job ? " disabled" : ""}>Transcrever de novo</button></h3>
        <div id="txProg">${progressHtml(job)}</div>
        ${d.turns.length > 6 ? `<label class="search tx-search">${icon("i-search")}<input type="search" id="txQ" placeholder="Buscar na transcrição" aria-label="Buscar na transcrição" value="${esc(txSearch)}" /></label>` : ""}
        <div class="tx-list" id="txList">${turnsHtml()}</div>
      </div>
      <div>
        <div class="sec" id="ctxSec" hidden></div>
        <div class="sec"><h3>Perguntas pendentes <span class="count">${pend.length || ""}</span></h3>${
          pend.length
            ? pend
                .map((q) =>
                  qaHtml(q, `<button class="link" type="button" data-qdone="${esc(q.id)}">Marcar respondida</button><button class="link" type="button" data-qmail="${esc(q.id)}">Responder por e-mail</button>`),
                )
                .join("")
            : `<p class="empty-line">Nenhuma.</p>`
        }</div>
        <div class="sec ata"><h3>Ata<span class="grow"></span>${editingMinutes ? "" : `<button class="link" type="button" id="ataEdit">Editar</button>`}</h3>
          ${
            editingMinutes
              ? `<textarea class="minutes-edit" id="minutesText" aria-label="Rascunho da ata">${esc(text)}</textarea>
                 <div class="minutes-foot"><span class="grow muted" id="minutesNote">${unsaved !== undefined ? "Alterações não salvas." : "Salva sozinha enquanto você escreve."}</span>
                 <button class="link" type="button" id="minutesDone">Concluir</button></div>`
              : `<p class="ata-text">${esc(text)}</p>`
          }
          ${noTurns && !approved ? `<p class="muted note">Sem falas transcritas, a ata não pode ser aprovada.</p>` : ""}
          <div class="ata-foot">${
            approved
              ? `<span class="ok-line">${icon("i-check")}Ata aprovada</span>`
              : `<button class="btn primary" type="button" id="ataApprove"${noTurns ? " disabled" : ""}>Aprovar ata</button>`
          }</div>
        </div>
      </div>
    </div>`;
  }

  function turnsHtml() {
    const d = current!;
    const job = openJobFor(d.summary.id);
    const q = txSearch.trim().toLowerCase();
    const shown = q ? d.turns.filter((t) => t.text.toLowerCase().includes(q)) : d.turns;
    const re = q ? new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi") : null;
    const hl = (s: string) => (re ? esc(s).replace(re, (x) => `<mark>${x}</mark>`) : esc(s));
    if (shown.length) return shown.map((t) => turnHtml(t, re ? hl : esc)).join("");
    return `<p class="empty-line">${job ? "As falas aparecem quando a transcrição terminar." : d.turns.length ? "Nada encontrado." : "Sem transcrição."}</p>`;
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
    return `<div class="progress" aria-live="polite"><div class="ln"><span>${line}</span><span class="grow"></span><button class="link" type="button" data-cancel-job="${esc(job.id)}">Cancelar</button></div>
      <div class="meter"><i style="width:${pctOf(job)}%"></i></div></div>`;
  }

  /** Tempo restante pelo ritmo até aqui: (agora − início) / feitas × faltam. */
  function remaining(j: Job): string {
    if (!j.started_at || !j.done || !j.total || j.done >= j.total) return "";
    const ms = ((Date.now() - j.started_at) / j.done) * (j.total - j.done);
    const s = Math.max(1, Math.round(ms / 1000));
    return s < 90 ? `${s} s` : `${Math.round(s / 60)} min`;
  }

  function bindMeeting() {
    viewEl.querySelectorAll<HTMLButtonElement>("[data-live-pause]").forEach((b) => (b.onclick = () => void toggleLivePause()));
    viewEl.querySelectorAll<HTMLButtonElement>("[data-live-stop]").forEach((b) => (b.onclick = () => pressEnd()));
    viewEl.querySelectorAll<HTMLButtonElement>("[data-cancel-job]").forEach(bindCancel);
    viewEl.querySelectorAll<HTMLButtonElement>("[data-jump-mail]").forEach((b) => {
      b.onclick = () => {
        returnTo = { meetingId: current!.summary.id, title: current!.summary.title, mailId: b.dataset.jumpMail! };
        hooks.openMail(b.dataset.jumpMail!);
      };
    });
    viewEl.querySelectorAll<HTMLButtonElement>("[data-copy]").forEach((b) => {
      b.onclick = async () => {
        const q = current?.questions.find((x) => x.id === b.dataset.copy);
        if (!q) return;
        await navigator.clipboard.writeText(citationText(q)).catch(() => {});
        b.textContent = "Copiado";
      };
    });

    if (!current) return bindDraft();
    const m = current.summary;
    $("#titleEdit", viewEl).onclick = () => editTitle(m.id, m.title);
    if (step !== "revisar") return;
    const reTx = viewEl.querySelector<HTMLButtonElement>("#reTx");
    if (reTx) reTx.onclick = () => void askRetranscribe();
    const txQ = viewEl.querySelector<HTMLInputElement>("#txQ");
    if (txQ)
      txQ.oninput = () => {
        txSearch = txQ.value;
        $("#txList", viewEl).innerHTML = turnsHtml();
      };
    viewEl.querySelectorAll<HTMLButtonElement>("[data-qdone]").forEach((b) => {
      b.onclick = async () => {
        await mapi.setQuestionState(b.dataset.qdone!, "respondida").catch(showErr);
        await reloadCurrent();
        void updateCounts();
      };
    });
    viewEl.querySelectorAll<HTMLButtonElement>("[data-qmail]").forEach((b) => {
      b.onclick = () => {
        const d = current!;
        const q = d.questions.find((x) => x.id === b.dataset.qmail)!;
        // A pergunta só muda de estado depois que o e-mail for enviado; cancelar não a tira das pendentes.
        hooks.openDraft(questionDraft(d, q), async () => {
          await mapi.setQuestionState(q.id, "virou_email").catch((e) => showErr(e));
          await reloadCurrent();
          void updateCounts();
        });
      };
    });
    const edit = viewEl.querySelector<HTMLButtonElement>("#ataEdit");
    if (edit)
      edit.onclick = () => {
        editingMinutes = true;
        renderMeeting();
        viewEl.querySelector<HTMLTextAreaElement>("#minutesText")?.focus();
      };
    const done = viewEl.querySelector<HTMLButtonElement>("#minutesDone");
    if (done)
      done.onclick = async () => {
        await flushOne(m.id);
        editingMinutes = false;
        await reloadCurrent();
      };
    const mt = viewEl.querySelector<HTMLTextAreaElement>("#minutesText");
    if (mt)
      mt.oninput = () => {
        minutesDraft.set(m.id, mt.value);
        const n = document.getElementById("minutesNote");
        if (n) n.textContent = "Alterações não salvas.";
        scheduleAutosave(m.id);
      };
    const ap = viewEl.querySelector<HTMLButtonElement>("#ataApprove");
    if (ap)
      ap.onclick = async () => {
        const d = current!;
        const text = minutesDraft.get(m.id) ?? d.minutes?.draft ?? defaultMinutes(d);
        ap.disabled = true;
        try {
          await mapi.saveMinutes(m.id, text, true);
          minutesDraft.delete(m.id);
          editingMinutes = false;
          hooks.toast("Ata aprovada.");
          await reloadCurrent();
        } catch (e) {
          ap.disabled = false;
          showErr(e);
        }
      };
    void renderSuggestions(m.id);
  }

  function bindDraft() {
    const d = draft!;
    const t = $<HTMLInputElement>("#newTitle", viewEl);
    const c = $<HTMLInputElement>("#newClient", viewEl);
    t.oninput = () => (d.title = t.value);
    c.oninput = () => {
      d.client = c.value;
      $("#winTitle").textContent = meetingTitle();
    };
    viewEl.querySelectorAll<HTMLButtonElement>("[data-where]").forEach((b) => {
      b.onclick = () => {
        if (d.mode !== b.dataset.where) dropSound();
        d.mode = b.dataset.where as MeetingMode;
        renderMeeting();
      };
    });
    $("#startRec", viewEl).onclick = () => void startFromDraft();
  }

  function bindCancel(b: HTMLButtonElement) {
    b.onclick = () => {
      b.disabled = true;
      void mapi.cancelJob(b.dataset.cancelJob!).catch((e) => hooks.toast(`Não foi possível cancelar: ${errText(e)}`, "error"));
    };
  }

  function editTitle(id: string, now: string) {
    const h = $("#titleEdit", viewEl).parentElement!;
    h.innerHTML = `<input class="title-input" id="titleIn" value="${esc(now)}" aria-label="Título da reunião" />`;
    const inp = $<HTMLInputElement>("#titleIn", viewEl);
    inp.focus();
    inp.select();
    let done = false;
    const finish = async (save: boolean) => {
      if (done) return;
      done = true;
      const t = inp.value.trim();
      if (save && t && t !== now) await mapi.updateMeetingInfo(id, t, null).catch(showErr);
      await reloadCurrent();
    };
    inp.onkeydown = (e) => {
      if (e.key === "Enter") void finish(true);
      if (e.key === "Escape") {
        e.stopPropagation();
        void finish(false);
      }
    };
    inp.onblur = () => void finish(true);
  }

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
    box.innerHTML = items.length ? `<h3>O Pauta reconheceu</h3><ul class="lines">${items.join("")}</ul>` : "";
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
      if (n && current?.summary.id === mid) n.textContent = "Não foi possível salvar sozinho. Tente Concluir.";
    }
  }

  async function flushOne(mid: string) {
    const t = autosaveTimers.get(mid);
    if (t !== undefined) window.clearTimeout(t);
    await autosave(mid);
  }

  /** Grava as atas pendentes (chamado antes de fechar o app). */
  async function flush() {
    for (const [mid, t] of autosaveTimers) window.clearTimeout(t), autosaveTimers.delete(mid);
    await Promise.all([...minutesDraft.keys()].map((mid) => autosave(mid)));
  }

  /** Reuniões › Excluir esta reunião (ou Delete na tela da reunião). Apaga de vez: pede confirmação. */
  async function deleteCurrent() {
    if (mode() !== "meeting" || !current) return;
    const m = current.summary;
    if (m.id === liveId) return hooks.toast("Encerre a gravação antes de excluir a reunião.");
    const ok = await openNoticeDialog({
      title: "Excluir reunião",
      lead: `“${m.title}” sai deste computador com falas, perguntas e ata. Não há Lixeira para reuniões: não pode ser desfeito.`,
      details: [],
      safeLabel: "Cancelar",
      actionLabel: "Excluir",
      actionStyle: "danger",
    });
    if (!ok) return;
    try {
      await mapi.deleteMeeting(m.id);
      minutesDraft.delete(m.id);
      hooks.toast("Reunião excluída deste computador.");
      backToList();
    } catch (e) {
      showErr(e);
    }
  }

  // ---------- ao vivo ----------
  function liveElapsedMs() {
    const now = pausedAt || Date.now();
    return now - liveStart - pausedMs;
  }

  function resetLiveClock() {
    liveStart = Date.now();
    pausedMs = 0;
    pausedAt = 0;
    liveStopping = false;
  }

  function liveStateLabel() {
    return liveStopping ? "Encerrando…" : livePaused ? "Pausada" : "Gravando";
  }

  function liveClock() {
    const s = Math.max(0, Math.floor(liveElapsedMs() / 1000));
    const mm = String(Math.floor((s % 3600) / 60)).padStart(2, "0");
    const ss = String(s % 60).padStart(2, "0");
    return s >= 3600 ? `${Math.floor(s / 3600)}:${mm}:${ss}` : `${mm}:${ss}`;
  }

  /** "Gravando 12:04" no topo da lateral: só existe enquanto há reunião ao vivo. */
  function renderLiveNav() {
    const nav = $("#liveNav");
    nav.hidden = !liveId;
    nav.classList.toggle("paused", livePaused);
    if (!liveId) return;
    $("#liveNavLabel").textContent = liveStateLabel();
    $("#liveNavClock").textContent = liveClock();
  }

  function rerenderLive() {
    renderLiveNav();
    if (mode() === "meetings") renderList();
    if (mode() === "meeting" && current?.summary.id === liveId) renderMeeting();
    else if (mode() === "meeting") renderSegment();
  }

  async function toggleLivePause() {
    if (!liveId || liveStopping) return;
    const want = !livePaused;
    // A tela muda na hora; o comando só troca uma flag e volta em seguida.
    applyPause(want);
    rerenderLive();
    const s = await mapi.pauseLive(want).catch((e) => (showErr(e), null));
    if (!s || s.paused !== want) {
      applyPause(!want);
      rerenderLive();
    }
  }

  function applyPause(paused: boolean) {
    if (paused && !pausedAt) pausedAt = Date.now();
    if (!paused && pausedAt) {
      pausedMs += Date.now() - pausedAt;
      pausedAt = 0;
    }
    livePaused = paused;
  }

  /** Padrão armado do app: o 1º clique arma por 3 s ("Confirmar" em vermelho), o 2º encerra. */
  function pressEnd() {
    if (!liveId || liveStopping) return;
    if (Date.now() < armedUntil) {
      armedUntil = 0;
      void stopLiveMeeting();
      return;
    }
    armedUntil = Date.now() + 3000;
    rerenderLive();
    window.setTimeout(() => {
      if (armedUntil && Date.now() >= armedUntil) {
        armedUntil = 0;
        rerenderLive();
      }
    }, 3050);
  }

  async function stopLiveMeeting() {
    if (!liveId || liveStopping) return;
    liveStopping = true;
    if (!pausedAt) pausedAt = Date.now();
    rerenderLive();
    await mapi.stopLive().catch((e) => {
      liveStopping = false;
      showErr(e);
      rerenderLive();
    });
  }

  // ---------- Nova gravação ----------
  /**
   * Abre o Preparar de uma reunião nova: Cliente e Assunto no topo, onde é a conversa,
   * o aviso LGPD. Só "Gravar" cria a reunião e começa a gravar.
   */
  async function openNewMeeting(preset?: MeetingMode) {
    if (liveId) {
      hooks.toast("Já há uma gravação em andamento. Encerre-a antes de começar outra.");
      await openMeeting(liveId, "gravar");
      return;
    }
    dropSound();
    const [notice, detected] = await Promise.all([
      mapi.getLgpdNotice().catch(() => ""),
      mapi.detectCallPlatform().catch(() => null),
      loadTinfo(),
      loadMic(),
      loadReady(),
    ]);
    if (!active) {
      active = true;
      state.view = "meetings";
      hooks.onEnter();
    }
    current = null;
    draft = {
      client: "", title: "", mode: preset ?? (detected ? "remota" : "presencial"),
      notice, detected, busy: false,
    };
    screen = "meeting";
    step = "preparar";
    applyChrome();
    renderMeeting();
    viewEl.querySelector<HTMLInputElement>("#newClient")?.focus();
    // Sem esperar: a tela já abriu com o que se sabia.
    if (ready?.outcome === "live" || ready?.no_credits) void checkCredits();
  }

  async function startFromDraft() {
    const d = draft;
    if (!d || d.busy) return;
    d.busy = true;
    $<HTMLButtonElement>("#startRec", viewEl).disabled = true;
    const input: CreateMeetingInput = {
      title: d.title.trim(),
      client_name: d.client.trim(),
      platform: d.mode === "presencial" ? "presencial" : (d.detected ?? "outra"),
      mode: d.mode,
      scope: "",
      client_key: null,
      participants: [],
      // O aviso fica à vista, acima do botão: clicar em Gravar é a confirmação de que os
      // participantes foram avisados (decisão do usuário: só o texto, sem caixa de marcar).
      consent_confirmed: true,
      consent_notice_text: d.notice,
    };
    let created: MeetingSummary | null = null;
    try {
      created = await mapi.createMeeting(input);
      const st = await mapi.startLive(created.id);
      liveId = st.meeting_id;
      livePaused = false;
      // O retrato do backend (`record_only`) confirma logo depois.
      liveRecordOnly = ready ? ready.outcome !== "live" : false;
      livePartial = "";
      resetLiveClock();
      renderLiveNav();
      await updateCounts();
      await openMeeting(created.id, "gravar");
    } catch (e) {
      // Se a gravação não começou, a reunião vazia não fica na lista.
      if (created) await mapi.deleteMeeting(created.id).catch(() => {});
      d.busy = false;
      if (draft === d) renderMeeting();
      hooks.alert("A gravação não começou", errText(e));
    }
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

  /** Barra de status: a fila só quando há trabalho rodando. */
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
              <span>${jobIsOpen(j) ? `<button class="link" type="button" data-cancel-job="${esc(j.id)}">Cancelar</button>` : j.meeting_id ? `<button class="link" type="button" data-open-meet="${esc(j.meeting_id)}">Abrir</button>` : ""}</span></li>`,
          )
          .join("")}</ul>`
      : `<p>Nada na fila.</p>`;
    d.querySelectorAll<HTMLButtonElement>("[data-cancel-job]").forEach(bindCancel);
    d.querySelectorAll<HTMLButtonElement>("[data-open-meet]").forEach((b) => {
      b.onclick = () => {
        d.close();
        void openMeeting(b.dataset.openMeet!, "revisar");
      };
    });
  }

  function onJobChange(all: Job[], changed: Job | null) {
    jobs = all;
    renderStatusJob();
    const q = document.getElementById("queueDlg") as HTMLDialogElement | null;
    if (q?.open) renderQueue();
    if (mode() === "meetings") renderList();
    paintReady();
    if (changed?.kind === "download_model" && !jobIsOpen(changed)) void downloadEnded(changed);
    if (mode() === "meeting" && current && step === "revisar") {
      const job = openJobFor(current.summary.id);
      const prog = document.getElementById("txProg");
      if (prog) {
        prog.innerHTML = progressHtml(job);
        prog.querySelectorAll<HTMLButtonElement>("[data-cancel-job]").forEach(bindCancel);
      }
      const reTx = document.getElementById("reTx") as HTMLButtonElement | null;
      if (reTx) reTx.disabled = Boolean(job);
    }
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
    await Promise.all([loadTinfo(), loadPending()]);
    if (document.querySelector("#transcDlg[open]")) return;
    const name = engineName(jobEngine(j));
    if (j.state === "failed") return hooks.toast(`Não foi possível baixar o ${name}: ${j.error ?? ""}`, "error");
    if (j.state !== "done") return;
    const n = pending?.items.length ?? 0;
    hooks.toast(n ? `${name} baixado. ${n} ${n > 1 ? "gravações esperam" : "gravação espera"} transcrição na lista de reuniões.` : `${name} baixado.`);
  }

  function onLive(u: LiveUpdate) {
    const here = current && current.summary.id === liveId ? current : null;
    switch (u.kind) {
      case "partial":
        livePartial = u.text;
        break;
      case "turn":
        livePartial = "";
        if (here && !here.turns.some((t) => t.id === u.turn.id)) here.turns.push(u.turn);
        break;
      case "question":
        if (here && !here.questions.some((q) => q.id === u.question.id)) here.questions.push(u.question);
        void updateCounts();
        break;
      case "cost":
        if (u.warn && !budgetWarned) {
          budgetWarned = true;
          hooks.toast("O gasto da OpenAI está perto do teto do mês. Veja em Reuniões › OpenAI e custos.");
        }
        return;
      case "backfilled":
        hooks.toast(u.turns ? `Falas do canal Eu transcritas: ${u.turns}.` : "O canal Eu não tinha falas reconhecíveis.");
        if (current) void reloadCurrent();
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
      case "ended": {
        const ended = liveId;
        liveId = null;
        livePaused = false;
        liveStopping = false;
        liveRecordOnly = false;
        livePartial = "";
        armedUntil = 0;
        renderLiveNav();
        hooks.toast("Reunião encerrada.");
        if (current && current.summary.id === ended) {
          stampFor = ended;
          step = "revisar";
          editingMinutes = false;
          void reloadCurrent();
        }
        void refresh();
        return;
      }
    }
    if (mode() === "meeting" && here && step === "gravar") renderMeeting();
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
        <p>Usada só nas reuniões: transcrição ao vivo e respostas com fonte. A chave fica cifrada neste computador.</p>
        <div class="budget-grid">
          <span>Chave</span><span>${s.has_key ? `<span class="num">${esc(s.masked_key ?? "")}</span> <button class="btn sm" type="button" id="keyDel">Remover</button>` : `<input id="keyIn" type="password" placeholder="sk-…" autocomplete="off" />`}</span>
          <span>Gasto em ${esc(s.budget.month)}</span><span class="num">${usd(s.budget.spent_usd)} de ${usd(s.budget.limit_usd)} (${pct}%)</span>
          <span></span><div class="meter-bar${s.budget.warn ? " warn" : ""}"><i style="width:${pct}%"></i></div>
          <span>Teto mensal (US$)</span><input id="limIn" type="number" min="1" step="1" value="${s.budget.limit_usd}" />
        </div>
        <details class="adv"${s.settings.answer_url ? " open" : ""}><summary>Avançado: modelos e endereço das respostas</summary>
          <p class="muted">A transcrição é sempre pela OpenAI. As respostas podem sair por um endereço compatível, como o 9Router, com chave própria. Vazio, usam a OpenAI.</p>
          <div class="budget-grid">
            <span>Modelo de transcrição</span><input id="mTr" value="${esc(s.settings.transcribe_model)}" spellcheck="false" />
            <span>Endereço das respostas</span><input id="aUrl" value="${esc(s.settings.answer_url)}" placeholder="OpenAI" spellcheck="false" />
            <span>Chave das respostas</span><span>${s.masked_answer_key ? `<span class="num">${esc(s.masked_answer_key)}</span> <button class="btn sm" type="button" id="aKeyDel">Remover</button>` : `<input id="aKeyIn" type="password" placeholder="opcional" autocomplete="off" />`}</span>
            <span>Modelo de respostas</span><input id="mAns" value="${esc(s.settings.answer_model)}" spellcheck="false" />
          </div>
        </details>
        <p class="muted">As demais preferências ficam em <button class="link" type="button" id="toPrefs">Arquivo › Preferências…</button></p>
        ${s.budget.blocked ? `<p class="err-line">Teto atingido: transcrição e respostas pausadas. <button class="btn sm" type="button" id="unlock">Liberar este mês</button></p>` : ""}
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
            lead: "A chave sai deste computador. Transcrição ao vivo e respostas param até você informar outra.",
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

  /** Preferências › Transcrição: o motor ao vivo (OpenAI) e o motor local, numa lista só. */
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
      const [t, s] = await Promise.all([loadTinfo(), mapi.getOpenAiStatus().catch(() => null), loadMic()]);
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
        <p class="muted">OpenAI, ${s?.has_key ? "conectada" : "sem chave"}. <button class="link" type="button" id="toOpenAi">OpenAI e custos…</button></p>
        <p class="dsub">Motor local</p>
        ${engineChoices(locals, "loc", st.local_engine, sideOf)}
        <p class="dnote">Usado em “Transcrever de novo” e nas reuniões gravadas sem a OpenAI. A velocidade é medida neste computador a cada transcrição.</p>
        <label class="check"><input type="checkbox" id="onlyOthers"${st.live_only_others ? " checked" : ""} /><span>Ao vivo, só a outra parte<small>O canal Eu fica na gravação e é transcrito ao encerrar. Metade do áudio vai à OpenAI.</small></span></label>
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
  document.querySelectorAll<HTMLButtonElement>("[data-meetings]").forEach((b) => {
    b.onclick = () => void enter(b.dataset.meetings as "all" | "pending");
  });
  $("#liveNavBtn").onclick = () => {
    if (liveId) void openMeeting(liveId, "gravar");
  };
  $("#meetBack").onclick = () => backToList();
  seg.querySelectorAll<HTMLButtonElement>("[data-step]").forEach((b) => {
    b.onclick = () => {
      if (b.disabled) return;
      step = b.dataset.step as Step;
      txSearch = "";
      renderMeeting();
      viewEl.scrollTop = 0;
    };
  });
  $("#statJob").onclick = () => openQueue();
  $("#demoNote").hidden = !isDemo;
  window.setInterval(() => {
    if (!liveId) return;
    const text = liveClock();
    document.querySelectorAll("[data-liveclock]").forEach((el) => (el.textContent = text));
  }, 1000);

  void mapi.onLive(onLive);

  // Estado ao vivo do backend: pausa e encerramento feitos na bandeja ou no painel
  // aparecem aqui também. O fim continua tratado pelo "ended" de onLive.
  const syncLive = (s: LiveSnapshot) => {
    if (!s.meeting_id) return;
    liveId = s.meeting_id;
    livePaused = s.paused;
    liveStopping = s.stopping;
    liveRecordOnly = Boolean(s.record_only);
    liveStart = s.started_at;
    pausedMs = s.paused_ms;
    pausedAt = s.paused || s.stopping ? Date.now() : 0;
    rerenderLive();
  };
  void mapi.onLiveState(syncLive);
  void mapi.getLiveState().then(syncLive);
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
      crumb.className = "btn crumb";
      crumb.innerHTML = `${icon("i-chev")}Voltar à reunião “${esc(back.title)}”`;
      crumb.onclick = () => {
        returnTo = null;
        void openMeeting(back.meetingId, "preparar");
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
          `<li><button type="button" class="line-btn" data-jump-meet="${esc(m.id)}"><span>${esc(m.title)}<small>${esc(PNAME[m.platform])}</small></span><span class="num">${ddmm(m.started_at)}</span></button></li>`,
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
    backToList,
    setSearch: (q: string) => {
      search = q;
      if (active && screen === "list") void refresh();
    },
    clearSearch,
    move,
    deleteCurrent: () => void deleteCurrent(),
    openNewMeeting: (m?: MeetingMode) => void openNewMeeting(m),
    /** "Revisar" no painel da bandeja: abre a reunião que acabou de ser gravada. */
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
  return `Reunião: ${m.title}\nCliente: ${m.client_name}\nData: ${new Date(m.started_at).toLocaleString("pt-BR")}\nParticipantes: ${people}\n\nEscopo:\n${m.scope}\n\nPerguntas do cliente:\n${qs || "- Nenhuma."}\n\nPendências:\n- `;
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
