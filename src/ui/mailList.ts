import type { SortBy } from "../api";
import { state } from "../state";
import {
  escapeHtml,
  formatDayGroupLabel,
  formatTimeHm,
  providerLabel,
  renderAccountMark,
} from "./marks";

export function renderSortIndicators(): void {
  const buttons = document.querySelectorAll<HTMLButtonElement>(".list-head [data-sort]");
  buttons.forEach((btn) => {
    const col = btn.dataset.sort as SortBy;
    if (state.sortBy === col) {
      btn.setAttribute("aria-sort", state.sortDir === "asc" ? "ascending" : "descending");
    } else {
      btn.setAttribute("aria-sort", "none");
    }
  });
}

export function renderMailList(callbacks: {
  onSelectMessage: (id: string) => void;
  onClearSearch: () => void;
  onAddAccount: () => void;
}): void {
  renderSortIndicators();
  const rowsEl = document.getElementById("rows");
  if (!rowsEl) return;

  if (state.messages.length === 0) {
    if (state.accounts.length === 0) {
      rowsEl.innerHTML = `
        <div class="empty">
          <strong>Nenhuma conta conectada</strong>
          Adicione Outlook, Gmail ou IMAP para começar a caixa de entrada.
          <br />
          <button class="btn" id="emptyAddAcct" type="button">Adicionar conta…</button>
        </div>
      `;
      document.getElementById("emptyAddAcct")?.addEventListener("click", callbacks.onAddAccount);
      return;
    }

    if (state.search.trim()) {
      const scope = state.accountFilter
        ? `Busca feita só em ${
            state.accounts.find((a) => a.id === state.accountFilter)?.display_name || "conta"
          }.`
        : `Busca feita nas ${state.accounts.length} conta${state.accounts.length === 1 ? "" : "s"}.`;
      rowsEl.innerHTML = `
        <div class="empty">
          <strong>Nenhum e-mail com “${escapeHtml(state.search.trim())}”</strong>
          ${escapeHtml(scope)}
          <br />
          <button class="btn" id="clearQ" type="button">Limpar busca</button>
        </div>
      `;
      document.getElementById("clearQ")?.addEventListener("click", callbacks.onClearSearch);
      return;
    }

    rowsEl.innerHTML = `<div class="empty"><strong>Nenhum e-mail nesta pasta</strong>Tudo sincronizado.</div>`;
    return;
  }

  const groupByDay = state.sortBy === "date";
  let lastDay = "";
  const parts: string[] = [];

  for (const m of state.messages) {
    if (groupByDay) {
      const dayLabel = formatDayGroupLabel(m.date_iso);
      if (dayLabel !== lastDay) {
        lastDay = dayLabel;
        parts.push(`<div class="group">${escapeHtml(dayLabel)}</div>`);
      }
    }

    const isSelected = state.selectedMessageId === m.id;
    const isUrgent = /^urgente\s*[—:-]/i.test(m.subject);
    const cleanSubj = isUrgent ? m.subject.replace(/^urgente\s*[—:-]\s*/i, "") : m.subject;
    const previewSuffix = m.preview ? ` — ${escapeHtml(m.preview)}` : "";

    const repliedIcon = m.replied_at_local
      ? `<svg class="i rep" role="img" aria-label="Respondido ${escapeHtml(m.replied_at_local)}"><title>Respondido ${escapeHtml(m.replied_at_local)}</title><use href="#i-reply"/></svg>`
      : "";

    const unreadDot = m.is_read_local
      ? `<span class="udot"></span>`
      : `<span class="udot" role="img" aria-label="Não lido"></span>`;

    parts.push(`
      <div
        class="row${m.is_read_local ? "" : " unread"}"
        role="option"
        data-id="${escapeHtml(m.id)}"
        aria-selected="${isSelected ? "true" : "false"}"
      >
        ${unreadDot}
        ${renderAccountMark(m.provider)}
        <span class="from" title="${escapeHtml(m.from_email)}">${escapeHtml(m.from_name)}</span>
        <span class="subj">${isUrgent ? '<span class="flag">Urgente · </span>' : ""}<b>${escapeHtml(cleanSubj)}</b>${previewSuffix}</span>
        <span class="time" title="${providerLabel(m.provider)}">${repliedIcon}${escapeHtml(formatTimeHm(m.date_iso))}</span>
      </div>
    `);
  }

  rowsEl.innerHTML = parts.join("");

  rowsEl.querySelectorAll<HTMLElement>(".row").forEach((row) => {
    row.onclick = () => {
      const id = row.dataset.id;
      if (id) callbacks.onSelectMessage(id);
    };
  });
}

export function scrollSelectedRowIntoView(): void {
  const row = document.querySelector<HTMLElement>('.row[aria-selected="true"]');
  row?.scrollIntoView({ block: "nearest" });
}
