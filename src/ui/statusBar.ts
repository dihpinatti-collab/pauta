import { state } from "../state";
import { escapeHtml, formatMenuClock, providerLabel } from "./marks";

export function renderStatusBar(): void {
  const statEl = document.getElementById("stat");
  const accountsEl = document.getElementById("status-accounts");
  const menuSyncDot = document.getElementById("menu-sync-dot");
  const menuSyncLabel = document.getElementById("menu-sync-label");
  const clockEl = document.getElementById("menu-clock");

  if (clockEl) {
    clockEl.textContent = formatMenuClock();
  }

  // Na seção Reuniões a contagem da barra é da própria seção.
  if (statEl && state.view === "mail") {
    const total = state.counts.total;
    const unread = state.counts.unread;
    const eLabel = total === 1 ? "e-mail" : "e-mails";
    const nLabel = unread === 1 ? "novo" : "novos";
    const acctSuffix = state.accountFilter
      ? ` · ${
          state.accounts.find((a) => a.id === state.accountFilter)?.display_name ||
          providerLabel(
            state.accounts.find((a) => a.id === state.accountFilter)?.provider || "imap"
          )
        }`
      : "";
    statEl.textContent = `${total} ${eLabel} · ${unread} ${nLabel}${acctSuffix}`;
  }

  if (!accountsEl) return;
  // O estado das contas é da seção E-mail; em Reuniões a barra fica só com a contagem e a fila.
  accountsEl.hidden = state.view !== "mail";

  if (state.accounts.length === 0) {
    accountsEl.textContent = "Nenhuma conta conectada";
    if (menuSyncLabel) menuSyncLabel.textContent = "Sem contas";
    if (menuSyncDot) menuSyncDot.className = "dot warn";
    return;
  }

  let hasError = false;
  let hasOffline = false;
  let lastTime = "";

  const segments = state.statuses.map((s) => {
    if (s.last_sync_iso) {
      const hm = new Date(s.last_sync_iso).toLocaleTimeString("pt-BR", {
        hour: "2-digit",
        minute: "2-digit",
      });
      lastTime = hm;
    }
    if (s.state === "ok") {
      return `<span class="st-ok">${escapeHtml(s.label)} ok</span>`;
    }
    if (s.state === "syncing") {
      return `<span class="st-ok">${escapeHtml(s.label)} sincronizando…</span>`;
    }
    if (s.state === "offline") {
      hasOffline = true;
      return `<span class="st-off">${escapeHtml(s.label)} offline: ${escapeHtml(s.detail || "sem conexão")}</span>`;
    }
    hasError = true;
    return `<span class="st-err">${escapeHtml(s.label)} erro: ${escapeHtml(s.detail || "falha")}</span>`;
  });

  const syncSuffix = lastTime ? ` · sincronizado ${escapeHtml(lastTime)}` : "";
  accountsEl.innerHTML = segments.join(" · ") + syncSuffix;

  if (menuSyncDot && menuSyncLabel) {
    if (hasError) {
      menuSyncDot.className = "dot err";
      menuSyncLabel.textContent = "Atenção em conta";
    } else if (hasOffline) {
      menuSyncDot.className = "dot warn";
      menuSyncLabel.textContent = "Modo offline (cache)";
    } else {
      menuSyncDot.className = "dot";
      const n = state.accounts.length;
      menuSyncLabel.textContent = `${n} ${n === 1 ? "conta sincronizada" : "contas sincronizadas"}`;
    }
  }
}
