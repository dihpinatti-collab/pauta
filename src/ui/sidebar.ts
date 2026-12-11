import { state } from "../state";
import { escapeHtml, renderAccountMarkSvg } from "./marks";

export function renderSidebar(callbacks: {
  onSelectFolder: (folder: "inbox" | "sent" | "archive") => void;
  onSelectAccount: (accountId: string | null) => void;
  onRemoveAccount: (accountId: string, email: string) => void;
}): void {
  const folderButtons = document.querySelectorAll<HTMLButtonElement>("#folder-list .nav-item");
  folderButtons.forEach((btn) => {
    const f = btn.dataset.folder as "inbox" | "sent" | "archive";
    btn.classList.toggle("is-active", state.folder === f);
    btn.onclick = () => callbacks.onSelectFolder(f);
  });

  const unreadBadge = document.getElementById("badge-inbox-unread");
  if (unreadBadge) {
    unreadBadge.textContent = String(state.counts.unread);
  }

  const list = document.getElementById("account-list");
  if (!list) return;

  const allActive = state.accountFilter === null ? "is-active" : "";
  let html = `
    <li>
      <button class="nav-item ${allActive}" type="button" data-account-filter="">
        <span class="account-nav-label">
          <span class="account-nav-text">Todas as contas</span>
        </span>
        <span class="nav-count">${state.accounts.length}</span>
      </button>
    </li>
  `;

  for (const acc of state.accounts) {
    const active = state.accountFilter === acc.id ? "is-active" : "";
    html += `
      <li class="account-nav-row">
        <button class="nav-item ${active}" type="button" data-account-filter="${escapeHtml(acc.id)}" title="${escapeHtml(acc.email)}">
          <span class="account-nav-label">
            ${renderAccountMarkSvg(acc.provider)}
            <span class="account-nav-text">${escapeHtml(acc.display_name)}</span>
          </span>
        </button>
        <button
          class="account-remove-btn"
          type="button"
          data-remove-account="${escapeHtml(acc.id)}"
          data-remove-email="${escapeHtml(acc.email)}"
          title="Remover conta do Pauta (não altera o servidor)"
          aria-label="Remover ${escapeHtml(acc.email)}"
        >&#x2715;</button>
      </li>
    `;
  }

  list.innerHTML = html;

  list.querySelectorAll<HTMLButtonElement>("[data-account-filter]").forEach((btn) => {
    btn.onclick = () => {
      const val = btn.dataset.accountFilter || "";
      callbacks.onSelectAccount(val === "" ? null : val);
    };
  });

  list.querySelectorAll<HTMLButtonElement>("[data-remove-account]").forEach((btn) => {
    btn.onclick = (e) => {
      e.stopPropagation();
      const id = btn.dataset.removeAccount!;
      const email = btn.dataset.removeEmail || "";
      callbacks.onRemoveAccount(id, email);
    };
  });
}
