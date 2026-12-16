import type { FolderKind } from "../api";
import { state } from "../state";
import { escapeHtml, formatTimeHm, providerLabel, renderAccountMark } from "./marks";

export function renderSidebar(callbacks: {
  onSelectFolder: (folder: FolderKind) => void;
  onSelectAccount: (accountId: string | null) => void;
  onRemoveAccount: (accountId: string, email: string) => void;
}): void {
  // "E-mail" abre a caixa de todas as contas. Contas e pastas só aparecem com a seção ativa.
  const inMail = state.view === "mail";
  const sub = document.getElementById("mailSub");
  if (sub) sub.hidden = !inMail;
  const inbox = document.getElementById("navInbox");
  if (inbox) {
    if (inMail && state.folder === "inbox" && state.accountFilter === null) inbox.setAttribute("aria-current", "true");
    else inbox.removeAttribute("aria-current");
    inbox.onclick = () => callbacks.onSelectAccount(null);
  }
  const inboxCount = document.getElementById("inboxCount");
  if (inboxCount) inboxCount.textContent = state.counts.unread > 0 ? String(state.counts.unread) : "";

  const acctList = document.getElementById("accts");
  if (acctList) {
    let html = "";

    for (const acc of state.accounts) {
      const isActive = state.view === "mail" && state.folder === "inbox" && state.accountFilter === acc.id;
      const unread = state.unreadByAccount[acc.id] || 0;
      const title =
        acc.display_name && acc.display_name !== acc.email
          ? acc.display_name
          : providerLabel(acc.provider);

      html += `
        <li>
          <button
            type="button"
            class="acct"
            ${isActive ? 'aria-current="true"' : ""}
            data-acct="${escapeHtml(acc.id)}"
            title="${escapeHtml(acc.email)}"
          >
            ${renderAccountMark(acc.provider)}
            <span class="label">
              ${escapeHtml(title)}
              <span class="addr">${escapeHtml(acc.email)}</span>
            </span>
            <span class="count">${unread > 0 ? unread : ""}</span>
          </button>
          <button
            type="button"
            class="acct-rm"
            data-rm-acct="${escapeHtml(acc.id)}"
            data-rm-email="${escapeHtml(acc.email)}"
            title="Remover conta do Pauta (não altera o servidor)"
            aria-label="Remover ${escapeHtml(acc.email)}"
          ><svg class="i"><use href="#i-x"/></svg></button>
        </li>
      `;
    }

    acctList.innerHTML = html;

    acctList.querySelectorAll<HTMLButtonElement>("[data-acct]").forEach((btn) => {
      btn.onclick = () => {
        const val = btn.dataset.acct;
        callbacks.onSelectAccount(val || null);
      };
    });

    acctList.querySelectorAll<HTMLButtonElement>("[data-rm-acct]").forEach((btn) => {
      btn.onclick = (e) => {
        e.stopPropagation();
        callbacks.onRemoveAccount(btn.dataset.rmAcct!, btn.dataset.rmEmail || "");
      };
    });
  }

  document.querySelectorAll<HTMLButtonElement>("#folders [data-folder]").forEach((btn) => {
    const f = btn.dataset.folder as FolderKind;
    if (state.view === "mail" && state.folder === f) {
      btn.setAttribute("aria-current", "true");
    } else {
      btn.removeAttribute("aria-current");
    }
    btn.onclick = () => callbacks.onSelectFolder(f);
  });

  const archBadge = document.getElementById("archCount");
  if (archBadge) {
    archBadge.textContent = state.counts.archived ? String(state.counts.archived) : "";
  }

  // Onde estou, na barra do topo
  const titleEl = document.getElementById("winTitle");
  if (titleEl && state.view === "mail") {
    if (state.folder === "sent") {
      titleEl.textContent = "Enviados";
    } else if (state.folder === "archive") {
      titleEl.textContent = "Arquivados";
    } else if (state.folder === "trash") {
      titleEl.textContent = "Lixeira";
    } else if (state.accountFilter) {
      const acc = state.accounts.find((a) => a.id === state.accountFilter);
      titleEl.textContent = `Entrada, ${acc ? acc.display_name || providerLabel(acc.provider) : "conta"}`;
    } else {
      titleEl.textContent = "Entrada";
    }
    document.title = `Pauta — ${titleEl.textContent}`;
  }
}

/** Pé da lateral: situação das contas. Tudo certo é uma linha só; erro diz qual conta e por quê. */
export function renderSync(): void {
  const foot = document.getElementById("syncFoot");
  if (!foot) return;
  foot.hidden = state.accounts.length === 0;
  const bad = state.statuses.filter((s) => s.state === "error" || s.state === "offline");
  const last = state.statuses.map((s) => s.last_sync_iso ?? "").sort().at(-1);
  const [dot, label] = foot.children;
  dot.className = `dot${bad.some((s) => s.state === "error") ? " err" : bad.length ? " warn" : ""}`;
  label.textContent = bad.length
    ? `${bad[0].label}: ${bad[0].detail || (bad[0].state === "offline" ? "sem conexão" : "falha ao sincronizar")}`
    : last
      ? `E-mail sincronizado às ${formatTimeHm(last)}`
      : "Sincronizando o e-mail…";
  foot.title = state.statuses.map((s) => `${s.label}: ${s.detail || (s.state === "ok" ? "em dia" : s.state)}`).join("\n");
}
