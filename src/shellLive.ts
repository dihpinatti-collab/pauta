// Estado ao vivo para as janelas pequenas (flyout da bandeja e barra mínima): o retrato
// do backend, o relógio e as perguntas do cliente desta reunião.
import {
  citationText,
  formatClock,
  liveElapsed,
  meetingsApi as mapi,
  type LiveSnapshot,
  type MeetingQuestion,
} from "./meetingsApi";

/** `confidential` vem do backend (gravação sigilosa: só grava, sem transcrição ao vivo). */
export type ShellSnapshot = LiveSnapshot & { confidential?: boolean };

export interface LiveView {
  snap: ShellSnapshot;
  questions: MeetingQuestion[];
  clock(): string;
  label(): string;
}

const EMPTY: ShellSnapshot = { meeting_id: null, paused: false, stopping: false, client: "", started_at: 0, paused_ms: 0 };

/** Assina o estado ao vivo e chama `render` a cada mudança e a cada segundo. */
export function watchLive(render: (v: LiveView) => void): LiveView {
  let receivedAt = Date.now();
  const view: LiveView = {
    snap: EMPTY,
    questions: [],
    clock: () => formatClock(liveElapsed(view.snap, receivedAt)),
    label: () => (view.snap.stopping ? "Encerrando…" : view.snap.paused ? "Pausada" : "Gravando"),
  };
  const apply = async (s: ShellSnapshot) => {
    const changed = s.meeting_id !== view.snap.meeting_id;
    view.snap = s;
    receivedAt = Date.now();
    if (changed) {
      view.questions = [];
      // Aberta no meio da reunião: as perguntas que já chegaram vêm do banco.
      if (s.meeting_id) view.questions = (await mapi.getMeeting(s.meeting_id).catch(() => null))?.questions ?? [];
    }
    render(view);
  };
  void mapi.onLiveState((s) => void apply(s));
  void mapi.getLiveState().then((s) => apply(s));
  void mapi.onLive((u) => {
    if (u.kind === "question") {
      view.questions.push(u.question);
      render(view);
    }
  });
  window.setInterval(() => view.snap.meeting_id && render(view), 1000);
  return view;
}

export function lastQuestion(v: LiveView): MeetingQuestion | null {
  return v.questions.length ? v.questions[v.questions.length - 1] : null;
}

export async function copyWithCitation(q: MeetingQuestion): Promise<boolean> {
  return navigator.clipboard.writeText(citationText(q)).then(
    () => true,
    () => false,
  );
}

export const esc = (s: string) =>
  s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

/** Última pergunta com resposta e fonte, ou um aviso discreto. */
export function questionHtml(q: MeetingQuestion | null): string {
  if (!q) return `<p class="muted">Nenhuma pergunta do cliente ainda.</p>`;
  const src = q.sources[0];
  return `<p class="q">“${esc(q.excerpt)}”</p>
    ${q.answer ? `<p class="a">${esc(q.answer)}</p>` : `<p class="muted">Buscando resposta…</p>`}
    ${src ? `<p class="src">Fonte: ${esc(src.title)}, ${esc(src.locator)}</p>` : ""}
    ${q.answer ? `<button class="btn" type="button" data-copy>Copiar com citação</button>` : ""}`;
}

/** Botão "armado": o 1º clique mostra "Confirmar" por 3 s; o 2º, dentro do prazo, executa. */
export function armedButton(btn: HTMLButtonElement, onConfirm: () => void, ms = 3000) {
  const label = btn.textContent || "Encerrar";
  let timer = 0;
  const disarm = () => {
    window.clearTimeout(timer);
    btn.classList.remove("armed");
    btn.textContent = label;
  };
  btn.addEventListener("click", () => {
    if (btn.classList.contains("armed")) {
      disarm();
      onConfirm();
      return;
    }
    btn.classList.add("armed");
    btn.textContent = "Confirmar";
    timer = window.setTimeout(disarm, ms);
  });
}
