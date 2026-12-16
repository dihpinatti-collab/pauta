/**
 * Avisos curtos (toast) e erros persistentes.
 *
 * Os modais do app abrem com `showModal()` e vão para a camada superior do navegador,
 * que fica acima de qualquer `z-index`. Por isso o aviso usa `popover="manual"`: ao ser
 * mostrado de novo ele volta ao topo dessa camada e fica visível por cima do modal.
 * Erros não somem sozinhos: ficam até o usuário fechar.
 */

type ToastEl = HTMLElement & { _t?: number };

const canPopover = typeof HTMLElement !== "undefined" && "showPopover" in HTMLElement.prototype;

/** Modais na ordem em que abriram; o último é o do topo. */
const modalStack: HTMLDialogElement[] = [];

/**
 * Com um modal aberto, tudo fora dele fica inerte (não recebe clique). Por isso o aviso
 * passa a morar dentro do modal do topo; como popover, continua posicionado pela janela.
 */
function host(): HTMLElement {
  for (let i = modalStack.length - 1; i >= 0; i--) {
    if (modalStack[i].open && modalStack[i].isConnected) return modalStack[i];
  }
  // Modal aberto antes de começar a acompanhar.
  return document.querySelector<HTMLDialogElement>("dialog:modal") ?? document.body;
}

function raise(el: HTMLElement): void {
  const h = host();
  if (el.parentElement !== h) h.appendChild(el);
  if (!canPopover) return;
  if (el.matches(":popover-open")) el.hidePopover();
  el.showPopover();
}

function hide(el: HTMLElement): void {
  el.hidden = true;
  if (canPopover && el.matches(":popover-open")) el.hidePopover();
}

/** Referência própria: o elemento pode sair do DOM junto com o modal que o hospedava. */
const toasts = new Map<string, ToastEl>();

function ensure(id: string, kind: "info" | "error"): ToastEl {
  let el = toasts.get(id) ?? null;
  if (el) return el;
  el = document.createElement("div") as ToastEl;
  el.id = id;
  el.className = kind === "error" ? "toast toast-error" : "toast";
  el.setAttribute("role", kind === "error" ? "alert" : "status");
  if (canPopover) el.setAttribute("popover", "manual");
  el.hidden = true;
  if (kind === "error") {
    el.innerHTML = `<span class="toast-text"></span><button type="button" class="toast-close" aria-label="Fechar aviso de erro">Fechar</button>`;
    el.querySelector<HTMLButtonElement>(".toast-close")!.addEventListener("click", () => hide(el!));
  }
  document.body.appendChild(el);
  toasts.set(id, el);
  return el;
}

/** Modal que abre ou fecha muda o topo: o aviso visível acompanha. */
let watching = false;
function watchDialogs(): void {
  if (watching || typeof MutationObserver === "undefined") return;
  watching = true;
  new MutationObserver((muts) => {
    let changed = false;
    for (const m of muts) {
      if (m.type === "childList") {
        // Um modal que redesenha o próprio conteúdo (innerHTML) apagaria o aviso junto.
        if (muts.length && !changed) changed = ["errToast", "toast"].some((id) => toasts.has(id) && !toasts.get(id)!.isConnected);
        continue;
      }
      if (!(m.target instanceof HTMLDialogElement)) continue;
      const d = m.target;
      const i = modalStack.indexOf(d);
      if (i >= 0) modalStack.splice(i, 1);
      if (d.open && d.matches(":modal")) modalStack.push(d);
      changed = true;
    }
    if (!changed) return;
    for (const id of ["errToast", "toast"]) {
      const el = toasts.get(id);
      if (el && !el.hidden) raise(el);
      else if (el && el.parentElement !== document.body) document.body.appendChild(el);
    }
  }).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["open"] });
}

/** Começa a acompanhar os modais logo na abertura do app, antes do primeiro aviso. */
export function initToasts(): void {
  watchDialogs();
}

/** Botão num aviso curto (ex.: "Continuar gravando"). O aviso fica mais tempo na tela. */
export interface ToastAction {
  label: string;
  run: () => void;
}

export function showToast(text: string, kind: "info" | "error" = "info", action?: ToastAction): void {
  watchDialogs();
  if (kind === "error") {
    const el = ensure("errToast", "error");
    el.querySelector(".toast-text")!.textContent = text;
    el.hidden = false;
    raise(el);
    return;
  }
  const el = ensure("toast", "info");
  el.textContent = text;
  if (action) {
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = action.label;
    b.onclick = () => {
      hide(el);
      action.run();
    };
    el.append(b);
  }
  el.hidden = false;
  raise(el);
  if (el._t) window.clearTimeout(el._t);
  el._t = window.setTimeout(() => hide(el), action ? 10_000 : 2600);
}

export function showErrorToast(text: string): void {
  showToast(text, "error");
}

/** Some com o aviso de erro quando a causa passou (ex.: transcrição reconectada). */
export function hideErrorToast(): void {
  const el = toasts.get("errToast");
  if (el) hide(el);
}
