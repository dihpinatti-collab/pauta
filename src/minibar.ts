// Barra mínima durante a gravação: ponto, relógio, perguntas (link para a janela principal),
// Pausar e Encerrar (armado: o segundo clique em 3 s confirma).
import { meetingsApi as mapi } from "./meetingsApi";
import { armedButton, watchLive, type LiveView } from "./shellLive";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const count = $<HTMLButtonElement>("count");
const pause = $<HTMLButtonElement>("pause");
const stop = $<HTMLButtonElement>("stop");

function render(v: LiveView) {
  const s = v.snap;
  document.body.classList.toggle("rec", !s.paused && !s.stopping);
  document.body.classList.toggle("paused", s.paused && !s.stopping);
  document.body.classList.toggle("stopping", s.stopping);
  $("clock").textContent = v.clock();
  pause.textContent = s.paused ? "Retomar" : "Pausar";
  pause.disabled = s.stopping;
  stop.disabled = s.stopping;
  const n = v.questions.length;
  count.hidden = n === 0;
  count.textContent = n === 1 ? "1 pergunta" : `${n} perguntas`;
}

const view = watchLive(render);

pause.onclick = () => void mapi.pauseLive(!view.snap.paused).catch(() => {});
count.onclick = () => void mapi.showMainWindow();
armedButton(stop, () => void mapi.stopLive().catch(() => {}));
