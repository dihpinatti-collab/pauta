// Flyout do clique esquerdo na bandeja: estado, relógio, Pausar/Encerrar e a última
// pergunta do cliente. Sem reunião, só os atalhos de nova gravação (o aviso LGPD
// acontece na janela principal).
import { getCurrentWindow } from "@tauri-apps/api/window";
import { jobIsOpen, meetingsApi as mapi, onJobs, type MeetingMode } from "./meetingsApi";
import { copyWithCitation, lastQuestion, questionHtml, watchLive, type LiveView } from "./shellLive";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const confirmBox = $("confirm");

function render(v: LiveView) {
  const s = v.snap;
  const live = Boolean(s.meeting_id);
  document.body.classList.toggle("rec", live && !s.paused && !s.stopping);
  document.body.classList.toggle("paused", live && s.paused && !s.stopping);
  document.body.classList.toggle("stopping", s.stopping);
  $("label").textContent = live ? v.label() : "Nada gravando";
  $("clock").textContent = live ? v.clock() : "";
  $("client").textContent = live ? s.client || "Cliente ainda não reconhecido" : "";
  $("idle").hidden = live;
  $("live").hidden = !live;
  if (!live) confirmBox.hidden = true;
  const pause = $<HTMLButtonElement>("pause");
  pause.textContent = s.paused ? "Retomar" : "Pausar";
  pause.disabled = s.stopping;
  $<HTMLButtonElement>("stop").disabled = s.stopping;
  const q = lastQuestion(v);
  const box = $("question");
  const html = questionHtml(q);
  if (box.dataset.html !== html) {
    box.innerHTML = html;
    box.dataset.html = html;
    const copy = box.querySelector<HTMLButtonElement>("[data-copy]");
    if (copy && q)
      copy.onclick = async () => {
        copy.textContent = (await copyWithCitation(q)) ? "Copiado" : "Não foi possível copiar";
        window.setTimeout(() => (copy.textContent = "Copiar com citação"), 1500);
      };
  }
}

const view = watchLive(render);

document.querySelectorAll<HTMLButtonElement>("[data-new]").forEach(
  (b) => (b.onclick = () => void mapi.openNewRecording(b.dataset.new as MeetingMode)),
);
$("pause").onclick = () => void mapi.pauseLive(!view.snap.paused).catch(() => {});
$("stop").onclick = () => {
  confirmBox.hidden = false;
  $("confirmNo").focus();
};
$("confirmNo").onclick = () => (confirmBox.hidden = true);
$("confirmYes").onclick = () => {
  confirmBox.hidden = true;
  void mapi.stopLive().catch(() => {});
};
$("open").onclick = () => void mapi.showMainWindow();
// Fila de trabalhos no rodapé: "Transcrevendo 40% · 2 na fila".
void onJobs((jobs) => {
  const open = jobs.filter(jobIsOpen);
  const run = open.find((j) => j.state === "running");
  let text = "";
  if (run) {
    const what = run.kind === "download_model" ? "Baixando o modelo" : "Transcrevendo";
    text = run.total ? `${what} ${Math.round((run.done / run.total) * 100)}%` : `${what}…`;
  } else if (open.length) text = "Trabalhos na fila";
  if (open.length > 1) text += ` · ${open.length} na fila`;
  $("jobs").textContent = text;
});
// "Encerrar" no menu da bandeja abre o flyout já na confirmação.
void mapi.onConfirmStop(() => {
  if (view.snap.meeting_id) $("stop").click();
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (!confirmBox.hidden) confirmBox.hidden = true;
  else if ("__TAURI_INTERNALS__" in window) void getCurrentWindow().hide();
});
