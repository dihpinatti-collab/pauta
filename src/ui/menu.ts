/** Menu suspenso ("…" da página e "Mais" da lateral), na camada superior do navegador. */
export interface MenuItem {
  label: string;
  /** Atalho, à direita. */
  hint?: string;
  danger?: boolean;
  disabled?: boolean;
  run: () => void;
}

let closeOpen = () => {};

/** `null` na lista vira uma linha separadora. */
export function openMenu(anchor: HTMLElement, items: (MenuItem | null)[]): void {
  const open = document.getElementById("menu");
  closeOpen();
  // Clicar de novo no mesmo botão só fecha.
  if (open?.dataset.from === anchor.id) return;
  const el = document.createElement("div");
  el.id = "menu";
  el.className = "menu";
  el.dataset.from = anchor.id;
  el.setAttribute("role", "menu");
  for (const it of items) {
    if (!it) {
      el.append(document.createElement("hr"));
      continue;
    }
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "menuitem");
    b.disabled = Boolean(it.disabled);
    if (it.danger) b.className = "danger";
    b.append(it.label);
    if (it.hint) {
      const s = document.createElement("small");
      s.textContent = it.hint;
      b.append(s);
    }
    b.onclick = () => {
      close();
      it.run();
    };
    el.append(b);
  }
  document.body.append(el);
  const a = anchor.getBoundingClientRect();
  const below = a.bottom + el.offsetHeight + 8 < innerHeight;
  el.style.top = `${below ? a.bottom + 4 : Math.max(8, a.top - el.offsetHeight - 4)}px`;
  el.style.left = `${Math.max(8, Math.min(a.left, innerWidth - el.offsetWidth - 8))}px`;

  const buttons = () => [...el.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
  const away = (e: Event) => {
    if (!el.contains(e.target as Node) && !anchor.contains(e.target as Node)) close();
  };
  const left = (e: FocusEvent) => {
    const to = e.relatedTarget as Node | null;
    if (to && !el.contains(to) && !anchor.contains(to)) close();
  };
  const keys = (e: KeyboardEvent) => {
    // Um atalho (Ctrl+N) troca de página: o menu da anterior não pode ficar aberto.
    if (e.ctrlKey) close();
    else if (e.key === "Escape") {
      e.stopPropagation();
      close();
      anchor.focus();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      const bs = buttons();
      const i = bs.indexOf(document.activeElement as HTMLButtonElement);
      bs[(i + (e.key === "ArrowDown" ? 1 : bs.length - 1) + bs.length) % bs.length]?.focus();
    }
  };
  function close() {
    closeOpen = () => {};
    el.removeEventListener("focusout", left);
    el.remove();
    document.removeEventListener("pointerdown", away, true);
    document.removeEventListener("keydown", keys, true);
  }
  closeOpen = close;
  el.addEventListener("focusout", left);
  document.addEventListener("pointerdown", away, true);
  document.addEventListener("keydown", keys, true);
  buttons()[0]?.focus();
}
