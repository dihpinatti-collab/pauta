import { state } from "../state";
import { escapeHtml } from "./marks";

export function renderStatusBar(): void {
  const countsEl = document.getElementById("status-counts");
  const accountsEl = document.getElementById("status-accounts");

  if (countsEl) {
    const total = state.counts.total;
    const unread = state.counts.unread;
    const eLabel = total === 1 ? "e-mail" : "e-mails";
    const nLabel = unread === 1 ? "novo" : "novos";
    countsEl.textContent = `${total} ${eLabel} · ${unread} ${nLabel}`;
  }

  if (!accountsEl) return;

  if (state.accounts.length === 0) {
    accountsEl.textContent = "Nenhuma conta conectada";
    return;
  }

  const segments = state.statuses.map((s) => {
    if (s.state === "ok") {
      return `<span class="status-seg-ok">${escapeHtml(s.label)} ok</span>`;
    }
    if (s.state === "syncing") {
      return `<span>${escapeHtml(s.label)} sincronizando…</span>`;
    }
    if (s.state === "offline") {
      return `<span class="status-seg-offline">${escapeHtml(s.label)} offline: ${escapeHtml(s.detail || "sem conexão")}</span>`;
    }
    return `<span class="status-seg-error">${escapeHtml(s.label)} erro: ${escapeHtml(s.detail || "falha")}</span>`;
  });

  accountsEl.innerHTML = segments.join(" <span>·</span> ");
}
