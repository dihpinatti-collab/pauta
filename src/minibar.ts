// Barra mínima durante a gravação: ponto, estado, relógio, Pausar, Encerrar e o
// contador de perguntas, que expande a barra com a última pergunta e a resposta.
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import { meetingsApi as mapi } from "./meetingsApi";
import { copyWithCitation, lastQuestion, questionHtml, watchLive, type LiveView } from "./shellLive";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const inTauri = "__TAURI_INTERNALS__" in window;
const panel = $("panel");
const confirmBox = $("confirm");
const count = $<HTMLButtonElement>("count");

function setExpanded(open: boolean) {
  panel.hidden = !open;
  count.setAttribute("aria-expanded", String(open));
  if (!open) confirmBox.hidden = true;
  if (inTauri) void getCurrentWindow().setSize(new LogicalSize(420, open ? 220 : 44));
}

function render(v: LiveView) {
  const s = v.snap;
  document.body.classList.toggle("rec", !s.paused && !s.stopping);
  document.body.classList.toggle("paused", s.paused && !s.stopping);
  document.body.classList.toggle("stopping", s.stopping);
  $("label").textContent = v.label();
  $("clock").textContent = v.clock();
  const pause = $<HTMLButtonElement>("pause");
  pause.textContent = s.paused ? "Retomar" : "Pausar";
  pause.disabled = s.stopping;
  $<HTMLButtonElement>("stop").disabled = s.stopping;
  const n = v.questions.length;
  count.textContent = n === 1 ? "1 pergunta" : `${n} perguntas`;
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

$("pause").onclick = () => void mapi.pauseLive(!view.snap.paused).catch(() => {});
count.onclick = () => setExpanded(panel.hidden);
$("stop").onclick = () => {
  setExpanded(true);
  confirmBox.hidden = false;
  $("confirmNo").focus();
};
$("confirmNo").onclick = () => (confirmBox.hidden = true);
$("confirmYes").onclick = () => {
  confirmBox.hidden = true;
  setExpanded(false);
  void mapi.stopLive().catch(() => {});
};
$("hide").onclick = () => void mapi.hideMinibar();
