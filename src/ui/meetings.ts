import {
  jobIsOpen,
  jobPosition,
  meetingsApi as mapi,
  onJobs,
  type CreateMeetingInput,
  type LiveSnapshot,
  type Job,
  type LiveUpdate,
  type MeetingDetail,
  type MeetingMode,
  type MeetingQuestion,
  type MeetingSummary,
  type Platform,
  type QuestionState,
  type TrainingItem,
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

const PNAME: Record<Platform, string> = {
  meet: "Google Meet", teams: "Microsoft Teams", zoom: "Zoom", whatsapp: "WhatsApp", presencial: "Presencial", outra: "Chamada",
};
const STATE_LABEL: Record<QuestionState, [string, string]> = {
  respondida: ["ok", "Respondida"], pendente: ["pend", "Pendente"], virou_email: ["mail", "Virou e-mail"],
};

const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => root.querySelector(sel) as T;
const hhmm = (iso: string) => new Date(iso).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
const dayLabel = (iso: string) => {
  const d = new Date(iso);
  const today = new Date();
  const diff = Math.round((new Date(today.toDateString()).getTime() - new Date(d.toDateString()).getTime()) / 86400000);
  const long = d.toLocaleDateString("pt-BR", { weekday: "long", day: "numeric", month: "long" });
  return diff === 0 ? `Hoje — ${long}` : diff === 1 ? `Ontem — ${long}` : long.charAt(0).toUpperCase() + long.slice(1);
};
const usd = (v: number) => `US$ ${v.toFixed(2).replace(".", ",")}`;
/** Duração real: segundos abaixo de 1 min (uma queda em 3 s não vira "1 min"). */
export const formatDuration = (startedIso: string, endedIso: string): string => {
  const s = Math.max(0, Math.round((new Date(endedIso).getTime() - new Date(startedIso).getTime()) / 1000));
  if (s < 60) return `${s} s`;
  const min = Math.round(s / 60);
  return min < 60 ? `${min} min` : `${Math.floor(min / 60)} h ${String(min % 60).padStart(2, "0")} min`;
};
/** Sem fim registrado só é "ao vivo" se for a gravação em andamento. */
const duration = (m: MeetingSummary, liveId: string | null) =>
  m.ended_at ? formatDuration(m.started_at, m.ended_at) : m.id === liveId ? "ao vivo" : "sem fim registrado";
const stampLabel = (m: MeetingSummary) => (m.end_reason ? "Interrompida" : m.ended_at ? "Gravada" : "Sem fim");
const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
type Draft = { to: string; subject: string; body: string; account_id?: string };

export function setupMeetings(hooks: MeetingsHooks) {
  let active = false;
  /** Seção Consulta › Normas: ocupa a área principal; `active` continua valendo (fora da Entrada). */
  let normsMode = false;
  let filter: "all" | "pending" = "all";
  let search = "";
  let list: MeetingSummary[] = [];
  let selected: string | null = null;
  /** Fila de trabalhos (transcrição da gravação, download do modelo), sempre atual. */
  let jobs: Job[] = [];
  let detail: MeetingDetail | null = null;
  let tab: "escopo" | "perguntas" | "transcricao" | "ata" = "perguntas";
  /** Texto da ata ainda não salvo, por reunião: sobrevive a troca de aba e a redesenhos. */
  const minutesDraft = new Map<string, string>();
  const autosaveTimers = new Map<string, number>();
  /** Reunião de onde o diretor pulou para um e-mail: permite voltar a ela. */
  let returnTo: { meetingId: string; title: string; mailId: string } | null = null;
  const showErr = (e: unknown) => hooks.alert("Não foi possível concluir", errText(e));

  // estado ao vivo
  let liveId: string | null = null;
  let livePaused = false;
  let liveStart = 0;
  // Tempo pausado não conta no relógio; "Encerrando" vale do clique até o fim chegar.
  let pausedMs = 0;
  let pausedAt = 0;
  let liveStopping = false;
  let liveTurns: { origin: string; at: string; text: string }[] = [];
  let liveQuestions: MeetingQuestion[] = [];
  let liveError = "";
  let quota = { spent: 0, limit: 50, warn: false };

  const rowsEl = $("#rows");
  const readEl = $("#read");
  const mailHeadEl = $("#mailHead");
  const meetHeadEl = $("#meetHead");
  const drawer = $("#drawer");
  const tabAgent = $<HTMLButtonElement>("#tabAgent");

  // ---------- navegação ----------
  function setNavCurrent() {
    document.querySelectorAll<HTMLButtonElement>("[data-meetings]").forEach((b) => {
      if (active && !normsMode && b.dataset.meetings === filter) b.setAttribute("aria-current", "true");
      else b.removeAttribute("aria-current");
    });
    document.querySelectorAll<HTMLButtonElement>("[data-consult]").forEach((b) => {
      if (normsMode) b.setAttribute("aria-current", "true");
      else b.removeAttribute("aria-current");
    });
  }

  async function enter(f: "all" | "pending") {
    active = true;
    if (normsMode) $("#body").classList.remove("reading");
    normsMode = false;
    state.view = "meetings";
    filter = f;
    document.querySelectorAll(".side #accts [aria-current], .side #folders [aria-current]").forEach((el) => el.removeAttribute("aria-current"));
    setNavCurrent();
    hooks.onEnter();
    applyChrome();
    await refresh();
  }

  /** Consulta › Normas: a busca de normas e o "Gerenciar normas…" na área principal. */
  function enterNorms() {
    active = true;
    normsMode = true;
    state.view = "meetings";
    detail = null;
    document.querySelectorAll(".side #accts [aria-current], .side #folders [aria-current]").forEach((el) => el.removeAttribute("aria-current"));
    setNavCurrent();
    hooks.onEnter();
    applyChrome();
    renderNorms();
    refreshDrawer();
  }

  function renderNorms() {
    $("#body").classList.add("reading");
    readEl.innerHTML = `<div class="read-inner scroll norms-pane">
      <h3>Normas</h3>
      <p class="muted">Busque na base de normas importada. Só norma conferida na fonte oficial sustenta respostas ao vivo.</p>
      <form class="ask" id="lawForm"><input id="lawQ" type="search" placeholder="Buscar na base de normas" aria-label="Buscar na base de normas" /><button class="btn" type="submit">Buscar</button></form>
      <div id="lawHits"></div>
      <p class="law-manage"><button class="btn" type="button" id="lawManage">Gerenciar normas…</button></p>
    </div>`;
    $("#lawManage").onclick = () => void openNorms();
    $("#lawForm").onsubmit = (e) => {
      e.preventDefault();
      void runLawSearch();
    };
    $("#stat").textContent = "Consulta · Normas";
    $("#winTitle").textContent = "Consulta — Normas";
  }

  function leave() {
    if (!active) return;
    active = false;
    normsMode = false;
    state.view = "mail";
    setNavCurrent();
    applyChrome();
  }

  /** Troca tudo o que é da seção: barra de ferramentas, cabeçalho da lista, busca e rótulos. */
  function applyChrome() {
    const m = active;
    mailHeadEl.hidden = m;
    meetHeadEl.hidden = !m;
    document.querySelectorAll<HTMLElement>("#toolbar [data-view]").forEach((el) => {
      el.hidden = el.dataset.view !== (m ? "meetings" : "mail");
    });
    $("#toolbar").setAttribute("aria-label", m ? "Ações da reunião" : "Ações do e-mail");
    const del = $("#del");
    del.title = m ? "Excluir a reunião deste computador" : "Clique duas vezes para mover para a Lixeira";
    const q = $<HTMLInputElement>("#q");
    q.placeholder = m ? "Buscar nas reuniões" : "Buscar nas contas";
    q.setAttribute("aria-label", m ? "Buscar reuniões" : "Buscar e-mails");
    q.value = normsMode ? "" : m ? search : state.search;
    rowsEl.setAttribute("aria-label", m ? "Reuniões" : "E-mails");
    $("section.list").setAttribute("aria-label", m ? "Reuniões" : "Caixa de entrada");
    const where = normsMode ? "Normas" : "Reuniões";
    $("main.window").setAttribute("aria-label", m ? `Pauta — ${where}` : "Pauta — Entrada");
    document.title = m ? `Pauta — ${where}` : "Pauta — Entrada";
    $("#body").classList.toggle("norms-view", normsMode);
    if (m && normsMode) {
      q.placeholder = "Buscar nas normas";
      q.setAttribute("aria-label", "Buscar normas");
    }
    $("#secMail").setAttribute("aria-pressed", String(!m));
    $("#secMeet").setAttribute("aria-pressed", String(m));
    const fs = document.querySelector('[data-action="focus-search"]');
    if (fs) fs.textContent = m ? "Buscar nas reuniões ( / )" : "Buscar nas contas ( / )";
    document.querySelectorAll<HTMLButtonElement>('[data-action="sort-date"], [data-action="sort-sender"]').forEach((b) => {
      b.disabled = m;
      b.title = m ? "A ordenação vale só para a Entrada" : "";
    });
    updateDeleteButton();
  }

  function updateDeleteButton() {
    if (active) $<HTMLButtonElement>("#del").disabled = !detail;
  }

  async function refresh() {
    try {
      list = await mapi.listMeetings(search, filter === "pending");
    } catch (e) {
      list = [];
      showErr(e);
    }
    await updateCounts();
    if (!active || normsMode) return;
    if (selected && !list.some((m) => m.id === selected)) selected = null;
    if (!selected && list.length) selected = list[0].id;
    renderList();
    await loadDetail();
  }

  async function updateCounts() {
    try {
      const all = filter === "all" && !search ? list : await mapi.listMeetings("", false);
      $("#meetCount").textContent = all.length ? String(all.length) : "";
      const pend = all.reduce((n, m) => n + m.pending_questions, 0);
      $("#meetPendCount").textContent = pend ? String(pend) : "";
    } catch {
      /* contagem é só informativa */
    }
  }

  function renderList() {
    let html = "";
    let lastDay = "";
    for (const m of list) {
      const day = dayLabel(m.started_at);
      if (day !== lastDay) {
        html += `<div class="group">${esc(day)}</div>`;
        lastDay = day;
      }
      const pend = m.pending_questions > 0;
      const rec = m.id === liveId;
      html += `<div class="row meet-row${pend ? " unread" : ""}${rec ? " recording" : ""}" role="option" data-mid="${esc(m.id)}" aria-selected="${selected === m.id}">
        ${rec ? '<span class="rec-dot" role="img" aria-label="Gravando"></span>' : `<span class="udot"${pend ? ' role="img" aria-label="Pergunta sem resposta"' : ""}></span>`}
        <span class="mark" title="${PNAME[m.platform]}"><svg><use href="#p-${m.platform}"/></svg></span>
        <span class="from">${esc(m.client_name || (rec ? "Gravando…" : "Sem cliente"))}</span>
        <span class="subj"><b>${esc(m.title)}</b>${m.scope ? ` — ${esc(m.scope)}` : ""}</span>
        <span class="time">${rec ? `<span class="num" data-liveclock>${liveClock()}</span>` : `${hhmm(m.started_at)} · ${duration(m, liveId)}${m.end_reason ? ` · <span class="interrupted" title="${esc(m.end_reason)}">interrompida</span>` : ""}`}</span></div>`;
    }
    rowsEl.innerHTML =
      html ||
      (search
        ? `<div class="empty"><strong>Nada para “${esc(search)}”</strong><button class="btn" type="button" id="meetClearSearch">Limpar busca</button></div>`
        : `<div class="empty"><strong>${filter === "pending" ? "Nenhuma pergunta pendente" : "Nenhuma reunião"}</strong>Comece uma em Nova gravação, na barra acima.</div>`);
    const clr = document.getElementById("meetClearSearch");
    if (clr) clr.onclick = () => clearSearch();
    rowsEl.querySelectorAll<HTMLElement>("[data-mid]").forEach((row) => {
      row.onclick = () => void select(row.dataset.mid!);
    });
    const pendN = list.filter((m) => m.pending_questions > 0).length;
    $("#stat").textContent = `${list.length} ${list.length === 1 ? "reunião" : "reuniões"} · ${pendN} com pendência`;
    $("#winTitle").textContent = `Reuniões — ${filter === "pending" ? "perguntas pendentes" : "todas"}`;
  }

  async function select(id: string) {
    selected = id;
    renderList();
    await loadDetail();
    document.getElementById("body")?.classList.add("reading");
    const back = document.getElementById("back");
    if (back) back.dataset.on = "1";
  }

  /** Teclado (j/k, setas): mesma navegação da Entrada. */
  function move(delta: number) {
    if (!active || normsMode || !list.length) return;
    const i = list.findIndex((m) => m.id === selected);
    const next = i === -1 ? (delta > 0 ? 0 : list.length - 1) : Math.max(0, Math.min(list.length - 1, i + delta));
    if (list[next].id !== selected) {
      void select(list[next].id);
      rowsEl.querySelector(`[data-mid="${CSS.escape(list[next].id)}"]`)?.scrollIntoView({ block: "nearest" });
    }
  }

  function clearSearch() {
    search = "";
    if (active) {
      $<HTMLInputElement>("#q").value = "";
      void refresh();
    }
  }

  async function loadDetail() {
    if (normsMode) return;
    if (!selected) {
      detail = null;
      updateDeleteButton();
      readEl.innerHTML = `<div class="none">Selecione uma reunião.</div>`;
      refreshDrawer();
      return;
    }
    try {
      detail = await mapi.getMeeting(selected);
    } catch (e) {
      detail = null;
      updateDeleteButton();
      readEl.innerHTML = `<div class="none">${esc(errText(e))}</div>`;
      return;
    }
    updateDeleteButton();
    renderRead();
    refreshDrawer();
  }

  // ---------- leitura ----------
  function citeHtml(q: MeetingQuestion) {
    return q.sources
      .map(
        (s) => `<div class="cite"><span class="ref">${esc(s.title)} · ${esc(s.locator)} · ${esc(hostOf(s.source_url))}</span><q>${esc(s.excerpt)}</q></div>`,
      )
      .join("");
  }

  function questionCard(q: MeetingQuestion) {
    const [cls, lbl] = STATE_LABEL[q.state];
    const body = q.answer
      ? `<div class="answer"><p>${esc(q.answer)}</p>${citeHtml(q)}<div class="sealrow"><span class="seal">Não revisado</span></div></div>`
      : `<div class="refused"><b>Sem resposta com fonte.</b> Nenhuma norma conferida na base sustenta esta pergunta. Responda depois, por e-mail.</div>`;
    return `<div class="qcard"><div class="qcard-head"><span class="num">${hhmm(q.at_iso)}</span><span class="qstate ${cls}">${lbl}</span>
      <span class="acts">${q.state === "pendente" ? `<button class="btn" type="button" data-qdone="${esc(q.id)}">Marcar respondida</button>` : ""}
      <button class="btn" type="button" data-qmail="${esc(q.id)}">Virar e-mail</button></span></div>
      <p class="q">${esc(q.excerpt)}</p>${body}</div>`;
  }

  function renderRead() {
    if (!detail) return;
    const m = detail.summary;
    const people = detail.participants.map((p) => (p.email ? `${p.name} (${p.email})` : p.name)).join(", ") || "—";
    const consent = detail.consent
      ? `Confirmado às ${hhmm(detail.consent.recorded_at)} · ${m.mode === "presencial" ? "Presencial (só microfone)" : "Remota (2 canais)"} · OpenAI EUA · 90 dias cifrada`
      : "Sem registro";
    let body = "";
    if (tab === "escopo") {
      body = `<div class="text">${esc(m.scope || "Sem escopo registrado.")}</div>`;
    } else if (tab === "perguntas") {
      body = detail.questions.length
        ? detail.questions.map(questionCard).join("")
        : `<p class="none" style="padding:0">Nenhuma pergunta do cliente nesta reunião.</p>`;
    } else if (tab === "transcricao") {
      body = `<div class="rec-info" id="recInfo" hidden></div>` + (detail.turns.length
        ? detail.turns
            .map(
              (t) =>
                `<div class="turn-row${t.origin === "outros" ? " other" : ""}"><span class="tm">${hhmm(t.at_iso)}</span><span class="who">${t.origin === "outros" ? "Cliente" : "Diretor"}</span><span>${esc(t.text)}</span></div>`,
            )
            .join("")
        : `<p class="none" style="padding:0">Sem falas transcritas.</p>`);
    } else {
      const unsaved = minutesDraft.get(m.id);
      const draft = unsaved ?? detail.minutes?.draft ?? defaultMinutes(detail);
      const note = unsaved !== undefined ? "Alterações não salvas." : detail.minutes ? (detail.minutes.approved ? "Ata aprovada." : "Rascunho salvo.") : "Rascunho ainda não salvo.";
      // Sem falas não há o que aprovar: a ata sairia vazia como se a reunião tivesse acontecido.
      const empty = detail.turns.length === 0;
      body = `${empty ? `<p class="notice" role="note">Esta reunião não tem falas transcritas, então a ata não pode ser aprovada. Você pode escrever um rascunho à mão.</p>` : ""}
        <textarea class="minutes-edit" id="minutesText" aria-label="Rascunho da ata">${esc(draft)}</textarea>
        <div class="minutes-foot"><span class="grow" id="minutesNote">${note}</span>
        <button class="btn" type="button" id="minutesSave">Salvar rascunho</button><button class="btn primary" type="button" id="minutesApprove"${empty ? ' disabled title="Sem falas transcritas"' : ""}>Aprovar ata</button></div>`;
    }
    const links = detail.related_emails.length
      ? `<ul>${detail.related_emails
          .map(
            (e) =>
              `<li><button type="button" data-jump-mail="${esc(e.id)}"><span><b>${esc(e.subject)}</b> · ${esc(e.from_name || e.from_email)}</span><span class="num">${new Date(e.date_iso).toLocaleDateString("pt-BR")}</span></button></li>`,
          )
          .join("")}</ul>`
      : `<p class="muted">Nenhum e-mail ligado a ${esc(m.client_name || "este cliente")}.</p>`;

    readEl.innerHTML = `<div class="read-inner scroll">
      <div class="head-wrap"><div><h3><button type="button" class="title-edit" id="titleEdit" title="Clique para renomear">${esc(m.title)}</button></h3>
        <div class="ctx-box" id="ctxBox" hidden></div>
        <dl class="meta meet-meta">
          <dt>Cliente</dt><dd>${esc(m.client_name || "—")}</dd>
          <dt>Participantes</dt><dd>${esc(people)}</dd>
          <dt>Consentimento</dt><dd>${esc(consent)}</dd>
          <dt>Custo</dt><dd class="num">${usd(m.cost_usd)}</dd>
          <dt>Apagar em</dt><dd class="num">${new Date(m.expires_at).toLocaleDateString("pt-BR")}</dd>
        </dl></div>
        ${m.id === liveId
          ? `<div class="stamp recording" aria-label="Gravando agora"><span class="rec-dot" aria-hidden="true"></span>${liveStateLabel()}<b class="num" data-liveclock>${liveClock()}</b><span class="live-ctl">${liveButtons()}</span>`
          : `<div class="stamp${m.end_reason ? " interrupted" : ""}" aria-label="Carimbo de gravação">${stampLabel(m)}<b>${hhmm(m.started_at)}</b>`}${new Date(m.started_at).toLocaleDateString("pt-BR", { day: "2-digit", month: "short", year: "numeric" })}<br>${PNAME[m.platform]}<span class="lido">${duration(m, liveId)}</span></div>
      </div>
      ${m.end_reason ? `<p class="end-reason" role="note"><b>Interrompida</b> — ${esc(m.end_reason)}</p>` : ""}
      <div class="mtabs" role="tablist">
        ${(
          [
            ["escopo", "Escopo"],
            ["perguntas", `Perguntas do cliente (${detail.questions.length})`],
            ["transcricao", "Transcrição"],
            ["ata", "Ata"],
          ] as const
        )
          .map(([k, l]) => `<button type="button" role="tab" aria-selected="${tab === k}" data-mtab="${k}">${l}</button>`)
          .join("")}
      </div>
      ${body}
      <div class="clinks"><h4>E-mails deste cliente</h4>${links}</div>
    </div>`;

    readEl.querySelectorAll<HTMLButtonElement>("[data-mtab]").forEach((b) => {
      b.onclick = () => {
        tab = b.dataset.mtab as typeof tab;
        renderRead();
        readEl.querySelector<HTMLButtonElement>(`[data-mtab="${tab}"]`)?.focus();
      };
    });
    $("#titleEdit").onclick = () => editTitle(m.id, m.title);
    bindLiveButtons(readEl);
    if (tab === "transcricao" && m.id !== liveId) void renderRecordingInfo(m.id, detail.turns.length);
    void renderSuggestions(m.id);
    const mt = document.getElementById("minutesText") as HTMLTextAreaElement | null;
    if (mt) {
      const mid = m.id;
      mt.oninput = () => {
        minutesDraft.set(mid, mt.value);
        const n = document.getElementById("minutesNote");
        if (n) n.textContent = "Alterações não salvas.";
        scheduleAutosave(mid);
      };
    }
    readEl.querySelectorAll<HTMLButtonElement>("[data-jump-mail]").forEach((b) => {
      b.onclick = () => {
        returnTo = { meetingId: m.id, title: m.title, mailId: b.dataset.jumpMail! };
        hooks.openMail(b.dataset.jumpMail!);
      };
    });
    readEl.querySelectorAll<HTMLButtonElement>("[data-qdone]").forEach((b) => {
      b.onclick = async () => {
        await mapi.setQuestionState(b.dataset.qdone!, "respondida");
        await refresh();
      };
    });
    readEl.querySelectorAll<HTMLButtonElement>("[data-qmail]").forEach((b) => {
      b.onclick = async () => {
        const q = detail!.questions.find((x) => x.id === b.dataset.qmail)!;
        // A pergunta só muda de estado depois que o e-mail for enviado; cancelar não a tira das pendentes.
        hooks.openDraft(questionDraft(detail!, q), async () => {
          await mapi.setQuestionState(q.id, "virou_email").catch((e) => showErr(e));
          await refresh();
        });
      };
    });
    const save = async (approved: boolean) => {
      const text = $<HTMLTextAreaElement>("#minutesText").value;
      const mid = detail!.summary.id;
      try {
        await mapi.saveMinutes(mid, text, approved);
        minutesDraft.delete(mid);
        hooks.toast(approved ? "Ata aprovada." : "Rascunho da ata salvo.");
        await loadDetail();
      } catch (e) {
        showErr(e);
      }
    };
    const ms = document.getElementById("minutesSave");
    if (ms) ms.onclick = () => void save(false);
    const ma = document.getElementById("minutesApprove");
    if (ma) ma.onclick = () => void save(true);
  }

  function editTitle(id: string, current: string) {
    const h = $("#titleEdit").parentElement!;
    h.innerHTML = `<input class="title-input" id="titleIn" value="${esc(current)}" aria-label="Título da reunião" />`;
    const inp = $<HTMLInputElement>("#titleIn");
    inp.focus();
    inp.select();
    let done = false;
    const finish = async (save: boolean) => {
      if (done) return;
      done = true;
      const t = inp.value.trim();
      if (save && t && t !== current) await mapi.updateMeetingInfo(id, t, null).catch(showErr);
      await refresh();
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

  /** Contexto que chega sozinho: cada sugestão vem com o motivo e um botão Confirmar. */
  async function renderSuggestions(id: string) {
    const s = await mapi.suggestContext(id).catch(() => null);
    const box = document.getElementById("ctxBox");
    if (!box || !s || detail?.summary.id !== id) return;
    const items: string[] = [];
    if (s.title) items.push(`<li><span>Título: <b>${esc(s.title)}</b><small>da primeira pergunta do cliente</small></span><button class="btn" type="button" data-ctx="title">Usar</button></li>`);
    if (s.client_name) items.push(`<li><span>Cliente: <b>${esc(s.client_name)}</b><small>${esc(s.client_evidence ?? "")}</small></span><button class="btn" type="button" data-ctx="client">Confirmar</button></li>`);
    s.participants.forEach((p, i) =>
      items.push(`<li><span>Participante: <b>${esc(p.name)}</b> &lt;${esc(p.email)}&gt;<small>${esc(p.evidence)}</small></span><button class="btn" type="button" data-ctx="p${i}">Confirmar</button></li>`),
    );
    box.hidden = !items.length;
    box.innerHTML = items.length ? `<h4>O Pauta reconheceu</h4><ul>${items.join("")}</ul>` : "";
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
        await refresh();
      };
    });
  }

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
      if (detail && detail.summary.id === mid) {
        detail.minutes = { id: detail.minutes?.id ?? "", draft: text, approved: false, updated_at: new Date().toISOString() };
      }
      const n = document.getElementById("minutesNote");
      if (n && detail?.summary.id === mid && !minutesDraft.has(mid)) n.textContent = "Rascunho salvo automaticamente.";
    } catch {
      const n = document.getElementById("minutesNote");
      if (n && detail?.summary.id === mid) n.textContent = "Não foi possível salvar sozinho. Use Salvar rascunho.";
    }
  }

  /** Grava as atas pendentes (chamado antes de fechar o app). */
  async function flush() {
    for (const [mid, t] of autosaveTimers) window.clearTimeout(t), autosaveTimers.delete(mid);
    await Promise.all([...minutesDraft.keys()].map((mid) => autosave(mid)));
  }

  /** Excluir da barra de ferramentas na seção Reuniões. Apaga de vez: pede confirmação nomeando a reunião. */
  async function deleteSelected() {
    if (!active || !detail) return;
    const m = detail.summary;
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
      selected = null;
      hooks.toast("Reunião excluída deste computador.");
      await refresh();
    } catch (e) {
      showErr(e);
    }
  }

  function liveElapsedMs() {
    const now = pausedAt || Date.now();
    return now - liveStart - pausedMs;
  }

  function resetLiveClock(paused = false) {
    liveStart = Date.now();
    pausedMs = 0;
    pausedAt = paused ? liveStart : 0;
    liveStopping = false;
  }

  function liveStateLabel() {
    return liveStopping ? "Encerrando…" : livePaused ? "Pausada" : "Gravando";
  }

  /** Controles da reunião ao vivo, iguais na gaveta da Reunião e na tela da reunião. */
  function liveButtons() {
    const off = liveStopping ? " disabled" : "";
    return `<button class="btn" type="button" data-live-pause${off}><svg class="i"><use href="#i-pause"/></svg>${livePaused ? "Retomar" : "Pausar"}</button>
      <button class="btn danger" type="button" data-live-stop${off}>Encerrar</button>`;
  }

  function bindLiveButtons(root: ParentNode) {
    root.querySelectorAll<HTMLButtonElement>("[data-live-pause]").forEach((b) => (b.onclick = () => void toggleLivePause()));
    root.querySelectorAll<HTMLButtonElement>("[data-live-stop]").forEach((b) => (b.onclick = () => void stopLiveMeeting()));
  }

  function rerenderLive() {
    renderLiveNav();
    if (drawer.classList.contains("open")) void renderLivePanel();
    if (active && selected === liveId) void loadDetail();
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

  async function stopLiveMeeting() {
    if (!liveId || liveStopping) return;
    const ok = await openNoticeDialog({
      title: "Encerrar reunião",
      lead: "A gravação para agora. O que ainda não foi transcrito fica na gravação local; use \"Transcrever depois\" se faltar alguma fala.",
      details: [],
      safeLabel: "Continuar gravando",
      actionLabel: "Encerrar",
      actionStyle: "danger",
    });
    if (!ok || !liveId) return;
    liveStopping = true;
    if (!pausedAt) pausedAt = Date.now();
    rerenderLive();
    await mapi.stopLive().catch((e) => {
      liveStopping = false;
      showErr(e);
      rerenderLive();
    });
  }

  function liveClock() {
    const s = Math.max(0, Math.floor(liveElapsedMs() / 1000));
    const mm = String(Math.floor((s % 3600) / 60)).padStart(2, "0");
    const ss = String(s % 60).padStart(2, "0");
    return s >= 3600 ? `${Math.floor(s / 3600)}:${mm}:${ss}` : `${mm}:${ss}`;
  }

  // ---------- gaveta da reunião ----------
  function setDrawer(open: boolean) {
    drawer.classList.toggle("open", open);
    tabAgent.setAttribute("aria-expanded", String(open));
    if (open) void renderLivePanel();
  }

  function refreshDrawer() {
    if (drawer.classList.contains("open")) void renderLivePanel();
  }

  /** Item "Gravando 12:48" no topo do menu: só existe enquanto há reunião ao vivo. */
  function renderLiveNav() {
    const nav = $("#liveNav");
    nav.hidden = !liveId;
    if (!liveId) return;
    $("#liveNavLabel").innerHTML = `${liveStateLabel()} <span class="num" data-liveclock>${liveClock()}</span>`;
    $("#liveNav").classList.toggle("paused", livePaused);
  }

  async function openLiveMeeting() {
    if (!liveId) return;
    selected = liveId;
    tab = "transcricao";
    await enter("all");
  }

  /** Gasto da OpenAI na barra de status: "OpenAI US$ x / y", com o aviso de teto. */
  function renderQuota() {
    const chip = $("#quota");
    chip.textContent = `OpenAI ${usd(quota.spent)} / ${usd(quota.limit)}`;
    chip.className = `quota-chip num${quota.spent >= quota.limit ? " blocked" : quota.warn ? " low" : ""}`;
  }

  async function loadQuota() {
    try {
      const s = await mapi.getOpenAiStatus();
      quota = { spent: s.budget.spent_usd, limit: s.budget.limit_usd, warn: s.budget.warn };
      renderQuota();
      $("#quota").hidden = !s.has_key;
      return s;
    } catch {
      return null;
    }
  }

  /** Motor de transcrição atual na barra de status. */
  async function loadEngine() {
    const el = $("#statEngine");
    const t = await mapi.getTranscriptionInfo().catch(() => null);
    if (!t) {
      el.hidden = true;
      return;
    }
    el.textContent = t.settings.engine === "openai" ? "OpenAI" : `Motor local · ${t.settings.local_model.replace(/_/g, "-")}`;
    el.hidden = false;
  }

  function questionRow(q: MeetingQuestion, copy: boolean) {
    return `<div class="qrow"><span class="tm">${hhmm(q.at_iso)}</span><div><p>${esc(q.excerpt)}</p>${
      q.answer
        ? `<div class="answer"><p>${esc(q.answer)}</p>${citeHtml(q)}<div class="sealrow"><span class="seal">Não revisado</span>${copy ? `<button class="btn" type="button" data-copy="${esc(q.id)}">Copiar com citação</button>` : ""}</div></div>`
        : `<div class="refused"><b>Sem fonte conferida.</b> Pergunta guardada como pendente para responder depois.</div>`
    }</div></div>`;
  }

  async function renderLivePanel() {
    const panel = $("#drawerMain");
    const noQuestions = `<p class="muted">Nenhuma pergunta do cliente ainda.</p>`;
    if (!liveId) {
      // Sem gravação: a reunião selecionada (só as perguntas pendentes dela) ou o convite para gravar.
      const shown = active && !normsMode ? detail : null;
      const pend = shown ? shown.questions.filter((q) => q.state === "pendente") : [];
      panel.innerHTML = `
        ${liveError ? `<p class="err-line">${esc(liveError)}</p>` : ""}
        <p class="muted">Nenhuma reunião gravando</p>
        <div class="sealrow"><span></span><button class="btn primary" type="button" id="drawerNew">Nova gravação</button></div>
        ${
          shown
            ? `<h3 class="dsec">Perguntas pendentes · ${esc(shown.summary.title)}</h3>${
                pend.length ? pend.map((q) => questionRow(q, false)).join("") : `<p class="muted">Nenhuma pergunta pendente nesta reunião.</p>`
              }`
            : ""
        }`;
      $("#drawerNew").onclick = () => {
        setDrawer(false);
        void openNewMeeting();
      };
      return;
    }
    const elapsed = Math.max(0, Math.floor(liveElapsedMs() / 1000));
    const clock = `${String(Math.floor(elapsed / 3600)).padStart(2, "0")}:${String(Math.floor((elapsed % 3600) / 60)).padStart(2, "0")}:${String(elapsed % 60).padStart(2, "0")}`;
    const title = list.find((m) => m.id === liveId)?.client_name ?? "";
    panel.innerHTML = `
      <div class="rec"><span class="live${livePaused ? " paused" : ""}" aria-hidden="true"></span>
        <div class="t"><b>${liveStateLabel()}</b><small>${title ? `${esc(title)} · ` : ""}<span class="num" id="liveClock">${clock}</span></small></div>
        ${liveButtons()}</div>
      ${liveError ? `<p class="err-line">${esc(liveError)}</p>` : ""}
      <h3 class="dsec">Perguntas do cliente</h3>
      ${liveQuestions.length ? liveQuestions.slice().reverse().map((q) => questionRow(q, true)).join("") : noQuestions}`;
    bindLiveButtons(panel);
    panel.querySelectorAll<HTMLButtonElement>("[data-copy]").forEach((b) => {
      b.onclick = async () => {
        const q = liveQuestions.find((x) => x.id === b.dataset.copy)!;
        const refs = q.sources.map((s) => `${s.title}, ${s.locator} (${s.source_url})`).join("; ");
        await navigator.clipboard.writeText(`${q.answer}\n\nFonte: ${refs}`).catch(() => {});
        hooks.toast("Resposta copiada com a citação.");
      };
    });
  }

  /** Abre o formulário de nova reunião na área de leitura da seção Reuniões. */
  /**
   * Nova gravação: modal de confirmação (aviso LGPD + onde é a conversa) e contagem 3‑2‑1
   * com Cancelar. Só ao fim da contagem a reunião é criada e o áudio começa a ser enviado.
   * Título, cliente e participantes chegam depois, como sugestões (ver renderSuggestions).
   */
  async function openNewMeeting(preset?: MeetingMode) {
    if (liveId) {
      hooks.toast("Já há uma gravação em andamento. Encerre-a na gaveta Reunião (Ctrl+J) antes de começar outra.");
      setDrawer(true);
      return;
    }
    const [notice, status, detected, tinfo] = await Promise.all([
      mapi.getLgpdNotice().catch(() => ""),
      mapi.getOpenAiStatus().catch(() => null),
      mapi.detectCallPlatform().catch(() => null),
      mapi.getTranscriptionInfo().catch(() => null),
    ]);
    // A gravação local sempre começa; sem motor pronto, a transcrição fica para depois.
    const engineWarn = !tinfo
      ? ""
      : tinfo.settings.engine === "local"
        ? tinfo.model.downloaded
          ? ""
          : "O modelo de transcrição local ainda não foi baixado: a reunião só grava e a transcrição fica para depois. Baixe em Preferências › Transcrição."
        : status && !status.has_key
          ? "Chave da OpenAI não cadastrada: a reunião só grava e a transcrição fica para depois. Informe em Reuniões › OpenAI e custos."
          : "";
    const d = recDialog();
    let mode: MeetingMode = preset ?? "remota";
    let timer: number | null = null;
    const stop = () => {
      if (timer !== null) window.clearInterval(timer);
      timer = null;
    };
    d.onclose = stop;

    const confirmStep = () => {
      d.innerHTML = `<div class="titlebar"><button class="close" type="button" aria-label="Fechar" data-x></button><h1 id="recDlgT">Nova gravação</h1></div>
        <div class="dbody">
          <div class="rec-where" role="radiogroup" aria-label="Onde é a conversa">
            <button type="button" role="radio" data-mode="remota" aria-checked="${mode === "remota"}">Chamada neste PC</button>
            <button type="button" role="radio" data-mode="presencial" aria-checked="${mode === "presencial"}">Na sala</button>
          </div>
          <p class="rec-hint">${
            mode === "presencial"
              ? "Só o microfone grava. Tudo o que for dito pode virar pergunta do cliente."
              : detected
                ? `Chamada detectada: <b>${PNAME[detected]}</b>. Seu microfone e o som do computador gravam em canais separados.`
                : "Entre na chamada neste computador. Seu microfone e o som do computador gravam em canais separados."
          }</p>
          <p class="rec-notice"><svg class="i"><use href="#i-shield"/></svg><span>${esc(notice)}</span></p>
          ${engineWarn ? `<p class="err-line">${esc(engineWarn)}</p>` : ""}
        </div>
        <div class="dfoot"><button class="btn" type="button" data-x>Cancelar</button><button class="btn primary" type="button" id="recOk">Avisei, gravar</button></div>`;
      d.querySelectorAll<HTMLButtonElement>("[data-x]").forEach((x) => (x.onclick = () => d.close()));
      d.querySelectorAll<HTMLButtonElement>("[data-mode]").forEach(
        (x) => (x.onclick = () => ((mode = x.dataset.mode as MeetingMode), confirmStep())),
      );
      $<HTMLButtonElement>("#recOk", d).focus();
      $<HTMLButtonElement>("#recOk", d).onclick = () => countdownStep();
    };

    const countdownStep = () => {
      let n = 3;
      d.innerHTML = `<div class="titlebar"><button class="close" type="button" aria-label="Fechar" data-x></button><h1 id="recDlgT">Nova gravação</h1></div>
        <div class="dbody rec-count"><span class="num" id="recN" aria-live="assertive">${n}</span><p>A gravação começa em instantes.</p></div>
        <div class="dfoot"><button class="btn" type="button" data-x>Cancelar</button><button class="btn primary" type="button" id="recNow">Começar agora</button></div>`;
      d.querySelectorAll<HTMLButtonElement>("[data-x]").forEach((x) => (x.onclick = () => d.close()));
      const go = () => {
        stop();
        d.close();
        void startRecording(mode, mode === "presencial" ? "presencial" : (detected ?? "outra"), notice);
      };
      $<HTMLButtonElement>("#recNow", d).onclick = go;
      $<HTMLButtonElement>("#recNow", d).focus();
      timer = window.setInterval(() => {
        n -= 1;
        if (n <= 0) return go();
        $("#recN", d).textContent = String(n);
      }, 1000);
    };

    confirmStep();
    if (!d.open) d.showModal();
  }

  function recDialog(): HTMLDialogElement {
    let d = document.getElementById("recDlg") as HTMLDialogElement | null;
    if (!d) {
      d = document.createElement("dialog");
      d.id = "recDlg";
      d.className = "rec-dlg";
      d.setAttribute("aria-labelledby", "recDlgT");
      document.body.appendChild(d);
    }
    return d;
  }

  async function startRecording(mode: MeetingMode, platform: Platform, notice: string) {
    const input: CreateMeetingInput = {
      title: "",
      client_name: "",
      platform,
      mode,
      scope: "",
      client_key: null,
      participants: [],
      consent_confirmed: true,
      consent_notice_text: notice,
    };
    let created: MeetingSummary | null = null;
    try {
      created = await mapi.createMeeting(input);
      const st = await mapi.startLive(created.id);
      liveId = st.meeting_id;
      livePaused = false;
      resetLiveClock();
      liveTurns = [];
      liveQuestions = [];
      liveError = "";
      tabAgent.querySelector(".live")?.removeAttribute("hidden");
      renderLiveNav();
      selected = created.id;
      tab = "transcricao";
      if (!active || normsMode) await enter(filter);
      else await refresh();
    } catch (e) {
      // Se a gravação não começou, a reunião vazia não fica na lista.
      if (created) await mapi.deleteMeeting(created.id).catch(() => {});
      hooks.alert("A gravação não começou", errText(e));
      if (active) await refresh();
    }
  }

  /** Gravação local: duração gravada e "Transcrever depois" (substitui as falas). */
  async function renderRecordingInfo(mid: string, turns: number) {
    const info = await mapi.getRecordingInfo(mid).catch(() => null);
    const box = document.getElementById("recInfo");
    if (!box || selected !== mid || !info?.has_recording) return;
    const min = Math.max(1, Math.round(info.seconds / 60));
    box.hidden = false;
    box.dataset.turns = String(turns);
    box.innerHTML = `<span>Gravação local cifrada: <b class="num">${info.seconds < 60 ? `${Math.round(info.seconds)} s` : `${min} min`}</b> de voz.</span>
      <span class="rec-job"></span>`;
    drawRecJob(mid);
  }

  /** A transcrição da gravação na fila: botão, posição, progresso e Cancelar. */
  function drawRecJob(mid: string) {
    const box = document.getElementById("recInfo");
    const slot = box?.querySelector<HTMLElement>(".rec-job");
    if (!box || !slot || selected !== mid) return;
    const job = jobs.find((j) => j.meeting_id === mid && j.kind === "transcribe_recording" && jobIsOpen(j));
    if (!job) {
      slot.innerHTML = `<button class="btn" type="button" id="recTranscribe">Transcrever depois</button>`;
      $("#recTranscribe", slot).onclick = async () => {
        if (Number(box.dataset.turns) > 0) {
          const ok = await openNoticeDialog({
            title: "Transcrever a gravação",
            lead: "A gravação inteira será transcrita de novo e as falas atuais desta reunião serão substituídas.",
            details: [],
            safeLabel: "Cancelar",
            actionLabel: "Transcrever",
          });
          if (!ok) return;
        }
        $<HTMLButtonElement>("#recTranscribe", slot).disabled = true;
        // Só enfileira: a resposta é imediata e o andamento chega pelo evento da fila.
        await mapi.transcribeRecording(mid).catch((e) => {
          hooks.toast(`Não foi possível transcrever a gravação: ${errText(e)}`, "error");
          drawRecJob(mid);
        });
      };
      return;
    }
    const pos = jobPosition(jobs, job.id);
    const label =
      job.state === "queued"
        ? `Na fila (${pos}º)`
        : job.total
          ? `Transcrevendo ${job.done} de ${job.total} falas`
          : "Preparando a transcrição…";
    const pct = job.total ? Math.round((job.done / job.total) * 100) : 0;
    slot.innerHTML = `<span class="rec-job-state" role="status">${esc(label)}</span>
      ${job.state === "running" ? `<span class="meter-bar" aria-hidden="true"><i style="width:${pct}%"></i></span>` : ""}
      <button class="btn" type="button" id="recCancel">Cancelar</button>`;
    $("#recCancel", slot).onclick = async () => {
      $<HTMLButtonElement>("#recCancel", slot).disabled = true;
      await mapi.cancelJob(job.id).catch((e) => hooks.toast(`Não foi possível cancelar: ${errText(e)}`, "error"));
    };
  }

  /** Fila de trabalhos: atualiza a reunião aberta e avisa quando uma transcrição termina. */
  /** Fila na gaveta da Reunião: cada trabalho aberto com andamento e Cancelar. */
  function renderJobsBox() {
    const open = jobs.filter(jobIsOpen);
    const what = (j: Job) => {
      if (j.kind === "download_model") return `Baixar o modelo ${j.arg ?? ""}`.trim();
      const m = list.find((x) => x.id === j.meeting_id);
      const who = m ? m.client_name || m.title : "reunião";
      return j.kind === "transcribe_director" ? `Canal Eu · ${who}` : `Transcrever · ${who}`;
    };
    const status = (j: Job) => {
      if (j.state === "queued") return `Na fila (${jobPosition(jobs, j.id)}º)`;
      if (!j.total) return "Começando…";
      return j.kind === "download_model" ? `${Math.round((j.done / j.total) * 100)}%` : `${j.done} de ${j.total} falas`;
    };
    setJobsBox(
      open
        .map(
          (j) => `<div class="job-row"><div class="job-t"><b>${esc(what(j))}</b><span class="muted num">${esc(status(j))}</span>
            <button class="btn" type="button" data-cancel-job="${esc(j.id)}">Cancelar</button></div>
            <div class="meter-bar"><i style="width:${j.total ? Math.min(100, Math.round((j.done / j.total) * 100)) : 0}%"></i></div></div>`,
        )
        .join(""),
    );
    document.querySelectorAll<HTMLButtonElement>("#jobsBox [data-cancel-job]").forEach((b) => {
      b.onclick = () => {
        b.disabled = true;
        void mapi.cancelJob(b.dataset.cancelJob!).catch((e) => showErr(e));
      };
    });
  }

  function onJobChange(list: Job[], changed: Job | null) {
    jobs = list;
    renderJobsBox();
    if (selected) drawRecJob(selected);
    if (!changed || changed.kind !== "transcribe_recording" || jobIsOpen(changed)) return;
    if (changed.state === "done") hooks.toast("Gravação transcrita.");
    else if (changed.state === "failed") hooks.toast(`Não foi possível transcrever a gravação: ${changed.error ?? ""}`, "error");
    else hooks.toast("Transcrição da gravação cancelada; as falas já transcritas ficaram.");
    if (active && changed.meeting_id === selected) void refresh();
  }

  function onLive(u: LiveUpdate) {
    switch (u.kind) {
      case "partial":
        break; // a fala parcial aparece só na aba Transcrição, depois de fechada
      case "turn":
        liveTurns.push({ origin: u.turn.origin, at: u.turn.at_iso, text: u.turn.text });
        break;
      case "question":
        liveQuestions.push(u.question);
        break;
      case "cost":
        quota = { spent: u.month_spent_usd, limit: u.month_limit_usd, warn: u.warn };
        renderQuota();
        break;
      case "backfilled":
        hooks.toast(u.turns ? `Falas do canal Eu transcritas: ${u.turns}.` : "O canal Eu não tinha falas reconhecíveis.");
        if (active) void refresh();
        break;
      case "reconnected":
        liveError = "";
        hideErrorToast();
        hooks.toast("Transcrição ao vivo reconectada.");
        break;
      case "error":
        liveError = u.message;
        // Persistente e acima dos modais: antes só aparecia com a gaveta lateral aberta.
        hooks.toast(`Falha na transcrição ao vivo: ${u.message}`, "error");
        break;
      case "ended":
        liveId = null;
        livePaused = false;
        liveStopping = false;
        tabAgent.querySelector(".live")?.setAttribute("hidden", "");
        if (liveError) hooks.toast(`Reunião interrompida: ${liveError}`, "error");
        else hooks.toast("Reunião encerrada. A ata pode ser escrita na aba Ata.");
        if (active) void refresh();
        break;
    }
    renderLiveNav();
    // A transcrição ao vivo fica na aba Transcrição; a gaveta só mostra estado e perguntas.
    if (u.kind !== "partial" && u.kind !== "turn" && drawer.classList.contains("open")) void renderLivePanel();
    if (active && selected === liveId && (u.kind === "turn" || u.kind === "question")) void loadDetail();
  }

  // ---------- normas (Consulta) ----------
  async function runLawSearch() {
    const q = $<HTMLInputElement>("#lawQ").value.trim();
    const out = $("#lawHits");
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
      : `<div class="refused"><b>Nada na base.</b> Importe a norma em Gerenciar normas…</div>`;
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
        if (e.key !== "Enter" || t.tagName !== "INPUT" || ["checkbox", "file", "radio"].includes(t.type)) return;
        const primary = d!.querySelector<HTMLButtonElement>(".dfoot .btn.primary");
        if (primary && !primary.disabled) {
          e.preventDefault();
          primary.click();
        }
      });
    }
    d.innerHTML = `<div class="titlebar"><button class="close" type="button" aria-label="Fechar" data-close></button><h1 id="${id}T">${esc(title)}</h1></div><div class="dbody"></div><div class="dfoot"></div>`;
    d.querySelector<HTMLButtonElement>("[data-close]")!.onclick = () => d!.close();
    return d;
  }

  async function openNorms() {
    const d = dialog("normsDlg", "Base de normas", true);
    const render = async () => {
      const norms = await mapi.listNorms().catch(() => []);
      d.querySelector(".dbody")!.innerHTML = `
        <p>Só normas <b>conferidas</b>, de fonte oficial e revisadas nos últimos 120 dias sustentam respostas ao vivo. Importações entram pendentes até você conferir o texto na fonte.</p>
        <ul class="laws">${
          norms
            .map(
              (n) => `<li><span>${esc(n.title)}</span><span class="acts"><span class="num ${n.is_valid_official ? "ok" : "pend"}">${
                n.is_valid_official ? `Conferida · ${esc(n.reviewed)}` : n.state === "conferida" ? "Revisão vencida" : "Pendente"
              }</span><button class="btn" type="button" data-confer="${esc(n.id)}">Conferi hoje</button><button class="btn danger" type="button" data-ndel="${esc(n.id)}">Excluir</button></span><small>${esc(hostOf(n.source))} · ${n.chunks_count} trechos</small></li>`,
            )
            .join("") || `<li><span>Nenhuma norma.</span></li>`
        }</ul>
        <h3 class="dsec">Importar documento</h3>
        <form class="mform" id="impForm" novalidate>
          <label class="field"><span>Arquivo</span><input id="impFile" type="file" accept=".pdf,.docx,.xlsx,.txt,.md" /></label>
          <label class="field"><span>Título</span><input id="impTitle" placeholder="Ex.: LC 214/2025" /></label>
          <label class="field"><span>Assunto</span><input id="impSubj" placeholder="Ex.: Reforma Tributária" /></label>
          <label class="field"><span>Fonte oficial</span><input id="impSrc" placeholder="https://www.planalto.gov.br/…" /></label>
          <label class="field"><span>Publicação</span><input id="impPub" type="date" /></label>
          <label class="field"><span>Vigência</span><input id="impEff" type="date" /></label>
          <p class="err-line" id="impErr" hidden></p>
        </form>`;
      d.querySelector(".dfoot")!.innerHTML = `<button class="btn" type="button" data-x>Cancelar</button><button class="btn primary" type="button" id="impGo">Importar</button>`;
      d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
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
    const render = async (msg = "") => {
      const s = await mapi.getOpenAiStatus().catch(() => null);
      if (!s) return;
      quota = { spent: s.budget.spent_usd, limit: s.budget.limit_usd, warn: s.budget.warn };
      renderQuota();
      const pct = Math.min(100, Math.round(s.budget.fraction * 100));
      d.querySelector(".dbody")!.innerHTML = `
        <p>Usada só nas reuniões: transcrição ao vivo e respostas com fonte. A chave fica cifrada neste computador.</p>
        <div class="budget-grid">
          <span>Chave</span><span>${s.has_key ? `<span class="num">${esc(s.masked_key ?? "")}</span> <button class="btn" type="button" id="keyDel">Remover</button>` : `<input id="keyIn" type="password" placeholder="sk-…" autocomplete="off" />`}</span>
          <span>Gasto em ${esc(s.budget.month)}</span><span class="num">${usd(s.budget.spent_usd)} de ${usd(s.budget.limit_usd)} (${pct}%)</span>
          <span></span><div class="meter-bar${s.budget.warn ? " warn" : ""}"><i style="width:${pct}%"></i></div>
          <span>Teto mensal (US$)</span><input id="limIn" type="number" min="1" step="1" value="${s.budget.limit_usd}" />
        </div>
        <details class="adv"><summary>Avançado: modelos da OpenAI</summary>
          <p class="muted">Só mude se a OpenAI trocar os nomes. Os padrões são os conferidos na documentação.</p>
          <div class="budget-grid">
            <span>Transcrição</span><input id="mTr" value="${esc(s.settings.transcribe_model)}" />
            <span>Respostas</span><input id="mAns" value="${esc(s.settings.answer_model)}" />
          </div>
        </details>
        <p class="muted">Preferências do e-mail ficam em <button class="btn" type="button" id="toPrefs">Arquivo › Preferências…</button></p>
        ${s.budget.blocked ? `<p class="err-line">Teto atingido: transcrição e respostas pausadas. <button class="btn" type="button" id="unlock">Liberar este mês</button></p>` : ""}
        ${msg ? `<p class="err-line">${esc(msg)}</p>` : ""}`;
      d.querySelector(".dfoot")!.innerHTML = `<button class="btn" type="button" data-x>Cancelar</button><button class="btn primary" type="button" id="oaSave">Salvar</button>`;
      d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
      $("#toPrefs", d).onclick = () => {
        d.close();
        hooks.openPrefs();
      };
      $("#quota").hidden = !s.has_key;
      const del = d.querySelector<HTMLButtonElement>("#keyDel");
      if (del)
        del.onclick = async () => {
          const ok = await openNoticeDialog({
            title: "Remover chave da OpenAI",
            lead: "A chave sai deste computador. Transcrição e respostas param até você informar outra.",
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
      const un = d.querySelector<HTMLButtonElement>("#unlock");
      if (un) un.onclick = async () => (await mapi.unlockBudget().catch((e) => showErr(e)), (hooks.toast("Liberado até o fim do mês."), render()));
      $("#oaSave", d).onclick = async () => {
        try {
          const key = d.querySelector<HTMLInputElement>("#keyIn")?.value.trim();
          // A chave é conferida na OpenAI antes de salvar; chave recusada volta como erro.
          const saved = key ? await mapi.setOpenAiKey(key) : null;
          if (saved?.key_warning) hooks.toast(`Chave salva, mas a conferência falhou: ${saved.key_warning}`, "error");
          const lim = Number($<HTMLInputElement>("#limIn", d).value);
          if (lim && lim !== s.budget.limit_usd) await mapi.setMonthlyLimit(lim);
          const tr = $<HTMLInputElement>("#mTr", d).value.trim();
          const an = $<HTMLInputElement>("#mAns", d).value.trim();
          if (tr !== s.settings.transcribe_model || an !== s.settings.answer_model) {
            await mapi.setOpenAiSettings({ ...s.settings, transcribe_model: tr, answer_model: an });
          }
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

  /** Preferências › Transcrição: motor (local ou OpenAI), modelo local e economia. */
  async function openTranscription() {
    const d = dialog("transcDlg", "Transcrição");
    /** Download do modelo na fila: barra, porcentagem e Cancelar. */
    const drawDownload = () => {
      const dl = d.querySelector<HTMLButtonElement>("#dlModel");
      const bar = d.querySelector<HTMLElement>("#dlBar");
      const job = jobs.find((j) => j.kind === "download_model" && jobIsOpen(j));
      if (!dl || !bar) return;
      if (!job) {
        bar.hidden = true;
        dl.disabled = false;
        dl.textContent = "Baixar…";
        return;
      }
      const pct = job.total ? Math.round((job.done / job.total) * 100) : 0;
      bar.hidden = false;
      (bar.firstElementChild as HTMLElement).style.width = `${pct}%`;
      dl.disabled = false;
      dl.textContent = job.state === "queued" ? `Na fila (${jobPosition(jobs, job.id)}º) · Cancelar` : `Baixando… ${pct}% · Cancelar`;
      dl.onclick = () => void mapi.cancelJob(job.id).catch((e) => showErr(e));
    };
    const offJobs = await onJobs((list, changed) => {
      jobs = list;
      if (!d.open) return;
      if (changed?.kind === "download_model" && !jobIsOpen(changed)) {
        if (changed.state === "done") hooks.toast("Modelo de transcrição baixado.");
        void render(changed.state === "failed" ? `Não foi possível baixar o modelo: ${changed.error ?? ""}` : "");
      } else drawDownload();
    });
    d.addEventListener("close", () => offJobs(), { once: true });
    const render = async (msg = "") => {
      const t = await mapi.getTranscriptionInfo().catch((e) => (showErr(e), null));
      if (!t) return;
      const st = t.settings;
      const perHour = (v: number) => (v === 0 ? "sem custo" : `cerca de ${usd(v)} por hora`);
      const mb = (m: string, n: number, label = m) => `<option value="${m}"${st.local_model === m ? " selected" : ""}>${label} (${n} MB)</option>`;
      d.querySelector(".dbody")!.innerHTML = `
        <fieldset class="engine-pick">
          <label class="pref-check"><input type="radio" name="eng" value="local"${st.engine === "local" ? " checked" : ""}${t.local_available ? "" : " disabled"} />
            <span><b>Neste computador (recomendado)</b>
            <small>${t.local_available ? `O áudio não sai da máquina. ${perHour(t.cost_per_hour_local)}. Mais lento em computadores sem placa de vídeo.` : "Esta versão do Pauta foi compilada sem o motor local."}</small></span></label>
          <label class="pref-check"><input type="radio" name="eng" value="openai"${st.engine === "openai" ? " checked" : ""} />
            <span><b>OpenAI (na nuvem)</b>
            <small>O áudio da reunião é enviado à OpenAI. ${perHour(t.cost_per_hour_openai)}; precisa de créditos na conta.</small></span></label>
        </fieldset>
        <div class="budget-grid">
          <span>Modelo local</span>
          <span><select id="locModel">${mb("base", 148)}${mb("small", 488)}${mb("medium", 1533)}${mb("large_v3_turbo", 574, "large-v3-turbo — melhor qualidade, mais lento")}</select>
          ${t.model.downloaded ? `<span class="muted">baixado</span>` : `<button class="btn" type="button" id="dlModel">Baixar…</button>`}</span>
        </div>
        <div class="meter-bar" id="dlBar" hidden><i style="width:0%"></i></div>
        <label class="pref-check"><input type="checkbox" id="onlyOthers"${st.live_only_others ? " checked" : ""} />
          <span><b>Transcrever ao vivo só a outra parte</b>
          <small>O canal "Eu" fica só na gravação local e é transcrito ao final da reunião. Metade do áudio ao vivo.</small></span></label>
        ${msg ? `<p class="err-line">${esc(msg)}</p>` : ""}`;
      d.querySelector(".dfoot")!.innerHTML = `<button class="btn" type="button" data-x>Cancelar</button><button class="btn primary" type="button" id="trSave">Salvar</button>`;
      d.querySelector<HTMLButtonElement>("[data-x]")!.onclick = () => d.close();
      const read = (): typeof st => ({
        engine: (d.querySelector<HTMLInputElement>("input[name=eng]:checked")?.value ?? st.engine) as typeof st.engine,
        local_model: $<HTMLSelectElement>("#locModel", d).value as typeof st.local_model,
        live_only_others: $<HTMLInputElement>("#onlyOthers", d).checked,
      });
      $<HTMLSelectElement>("#locModel", d).onchange = async () => {
        await mapi.setTranscriptionSettings({ ...st, local_model: read().local_model }).catch((e) => showErr(e));
        void loadEngine();
        await render();
      };
      const dl = d.querySelector<HTMLButtonElement>("#dlModel");
      if (dl)
        dl.onclick = async () => {
          const ok = await openNoticeDialog({
            title: "Baixar o modelo de transcrição",
            lead: `O Pauta vai baixar o modelo "${t.model.model}" do whisper.cpp (cerca de ${t.model.approx_mb} MB) do repositório público do projeto no Hugging Face. Depois disso a transcrição funciona sem internet.`,
            details: [],
            safeLabel: "Agora não",
            actionLabel: "Baixar",
          });
          if (!ok) return;
          dl.disabled = true;
          // Só enfileira; o progresso vem da fila (drawDownload).
          await mapi.downloadLocalModel().catch((e) => render(`Não foi possível baixar o modelo: ${errText(e)}`));
        };
      drawDownload();
      $("#trSave", d).onclick = async () => {
        try {
          const next = read();
          const saved = await mapi.setTranscriptionSettings(next);
          void loadEngine();
          if (saved.settings.engine === "local" && !saved.model.downloaded)
            hooks.toast("Motor local escolhido. Baixe o modelo antes da próxima reunião; sem ele, a reunião só grava.", "error");
          else hooks.toast("Preferências de transcrição salvas.");
          d.close();
        } catch (e) {
          await render(errText(e));
        }
      };
    };
    await render();
    if (!d.open) d.showModal();
  }

  // ---------- ligações ----------
  document.querySelectorAll<HTMLButtonElement>("[data-meetings]").forEach((b) => {
    b.onclick = () => void enter(b.dataset.meetings as "all" | "pending");
  });
  tabAgent.disabled = false;
  tabAgent.removeAttribute("aria-disabled");
  tabAgent.classList.add("on");
  tabAgent.onclick = () => setDrawer(!drawer.classList.contains("open"));
  $("#closeDrawer").onclick = () => {
    setDrawer(false);
    tabAgent.focus();
  };
  document.querySelectorAll<HTMLButtonElement>("[data-consult]").forEach((b) => (b.onclick = () => enterNorms()));
  $("#liveNavBtn").onclick = () => void openLiveMeeting();
  window.setInterval(() => {
    if (!liveId) return;
    const text = liveClock();
    const c = document.getElementById("liveClock");
    if (c) c.textContent = text;
    document.querySelectorAll("[data-liveclock]").forEach((el) => (el.textContent = text));
  }, 1000);

  void mapi.onLive(onLive);

  // Estado ao vivo do backend: pausa e encerramento feitos na bandeja, no flyout ou na
  // barra mínima aparecem aqui também. O fim continua tratado pelo "ended" de onLive.
  const syncLive = (s: LiveSnapshot) => {
    if (!s.meeting_id) return;
    liveId = s.meeting_id;
    livePaused = s.paused;
    liveStopping = s.stopping;
    liveStart = s.started_at;
    pausedMs = s.paused_ms;
    pausedAt = s.paused || s.stopping ? Date.now() : 0;
    tabAgent.querySelector(".live")?.removeAttribute("hidden");
    rerenderLive();
    renderLiveNav();
  };
  void mapi.onLiveState(syncLive);
  void mapi.getLiveState().then(syncLive);
  void onJobs(onJobChange);
  void loadQuota();
  void loadEngine();
  void updateCounts();

  /** Enfeita o e-mail aberto: volta à reunião de origem e lista as reuniões com o mesmo cliente. */
  async function decorateMail(mailId: string, fromEmail: string) {
    if (returnTo && returnTo.mailId !== mailId) returnTo = null;
    const inner = () => (state.selectedMessageId === mailId ? readEl.querySelector<HTMLElement>(".read-inner") : null);
    const back = returnTo;
    if (back && inner()) {
      const crumb = document.createElement("button");
      crumb.type = "button";
      crumb.className = "btn crumb";
      crumb.textContent = `‹ Voltar à reunião “${back.title}”`;
      crumb.onclick = async () => {
        returnTo = null;
        await enter("all");
        await select(back.meetingId);
      };
      inner()!.prepend(crumb);
    }
    const meets = await mapi.listMeetingsForEmail(fromEmail).catch(() => []);
    const host = inner();
    if (!host || !meets.length || host.querySelector(".mail-meets")) return;
    const box = document.createElement("div");
    box.className = "clinks mail-meets";
    box.innerHTML = `<h4>Reuniões com este cliente</h4><ul>${meets
      .map(
        (m) =>
          `<li><button type="button" data-jump-meet="${esc(m.id)}"><span><b>${esc(m.title)}</b> · ${esc(PNAME[m.platform])}</span><span class="num">${new Date(m.started_at).toLocaleDateString("pt-BR")}</span></button></li>`,
      )
      .join("")}</ul>`;
    box.querySelectorAll<HTMLButtonElement>("[data-jump-meet]").forEach((b) => {
      b.onclick = async () => {
        await enter("all");
        await select(b.dataset.jumpMeet!);
      };
    });
    host.appendChild(box);
  }

  return {
    isActive: () => active,
    decorateMail: (id: string, from: string) => void decorateMail(id, from),
    flush,
    enter,
    enterNorms,
    openDrawer: () => setDrawer(true),
    leave,
    setSearch: (q: string) => {
      if (!normsMode) search = q;
      if (normsMode) {
        const f = document.getElementById("lawQ") as HTMLInputElement | null;
        if (f) f.value = q;
        void runLawSearch();
      } else if (active) void refresh();
    },
    clearSearch,
    move,
    deleteSelected: () => void deleteSelected(),
    hasSelection: () => Boolean(detail),
    openNewMeeting: (mode?: MeetingMode) => void openNewMeeting(mode),
    toggleDrawer: () => setDrawer(!drawer.classList.contains("open")),
    closeDrawer: () => setDrawer(false),
    isDrawerOpen: () => drawer.classList.contains("open"),
    openNorms: () => void openNorms(),
    openTraining: () => void openTraining(),
    openOpenAi: () => void openOpenAi(),
    openTranscription: () => void openTranscription(),
  };
}

/**
 * Ponto de ligação da fila de trabalhos: preenche o bloco "Fila" da gaveta Reunião (`#jobsBox`).
 * Passe o HTML da fila; vazio mostra "Nenhum trabalho na fila".
 */
export function setJobsBox(html = ""): void {
  const box = document.getElementById("jobsBox");
  if (box) box.innerHTML = html || `<p class="muted">Nenhum trabalho na fila</p>`;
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
