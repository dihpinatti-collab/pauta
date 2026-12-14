// Painel da bandeja (clique esquerdo): gravando, cliente, relógio, estado, Pausar e
// Encerrar (armado); sem gravação, só "Nova gravação" (o aviso LGPD fica na janela principal).
import { getCurrentWindow } from "@tauri-apps/api/window";
import { jobIsOpen, meetingsApi as mapi, onJobs } from "./meetingsApi";
import { armedButton, watchLive, type LiveView } from "./shellLive";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const pause = $<HTMLButtonElement>("pause");
const stop = $<HTMLButtonElement>("stop");

function subline(v: LiveView): string {
  const s = v.snap;
  const base = s.stopping ? "Encerrando…" : s.paused ? "Pausada" : s.confidential ? "Só gravando · sigilosa" : "Transcrevendo ao vivo";
  const n = v.questions.length;
  return n > 0 ? `${base} · ${n === 1 ? "1 pergunta" : `${n} perguntas`}` : base;
}

function render(v: LiveView) {
  const s = v.snap;
  const live = Boolean(s.meeting_id);
  document.body.classList.toggle("rec", live && !s.paused && !s.stopping);
  document.body.classList.toggle("paused", live && s.paused && !s.stopping);
  document.body.classList.toggle("stopping", s.stopping);
  $("idle").hidden = live;
  $("live").hidden = !live;
  if (!live) return;
  $("client").textContent = s.client || "Cliente ainda não reconhecido";
  $("clock").textContent = v.clock();
  $("sub").textContent = subline(v);
  pause.textContent = s.paused ? "Retomar" : "Pausar";
  pause.disabled = s.stopping;
  stop.disabled = s.stopping;
}

const view = watchLive(render);

$("new").onclick = () => void mapi.openNewRecording(null);
pause.onclick = () => void mapi.pauseLive(!view.snap.paused).catch(() => {});
armedButton(stop, () => void mapi.stopLive().catch(() => {}));
$("open").onclick = () => void mapi.showMainWindow();

// Nome do cliente por reunião, para a fila dizer "Transcrevendo Cliente 40%".
const clients = new Map<string, string>();
async function clientOf(meetingId: string): Promise<string> {
  if (!clients.has(meetingId)) {
    const name = await mapi.getMeeting(meetingId).then((d) => d.summary.client_name).catch(() => "");
    clients.set(meetingId, name);
  }
  return clients.get(meetingId) ?? "";
}

// Fila no rodapé: "Transcrevendo Cliente 40%" ou "Nada na fila".
void onJobs(async (jobs) => {
  const open = jobs.filter(jobIsOpen);
  const run = open.find((j) => j.state === "running");
  let text = "Nada na fila";
  if (run) {
    const client = run.meeting_id ? await clientOf(run.meeting_id) : "";
    const what = run.kind === "download_model" ? "Baixando o modelo" : client ? `Transcrevendo ${client}` : "Transcrevendo";
    text = run.total ? `${what} ${Math.round((run.done / run.total) * 100)}%` : `${what}…`;
  } else if (open.length) text = "Trabalhos na fila";
  if (open.length > 1) text += ` · ${open.length} na fila`;
  $("jobs").textContent = text;
});
// "Encerrar" no menu da bandeja arma o botão do painel.
void mapi.onConfirmStop(() => {
  if (view.snap.meeting_id && !stop.classList.contains("armed")) stop.click();
});
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && "__TAURI_INTERNALS__" in window) void getCurrentWindow().hide();
});
