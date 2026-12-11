import type { SortBy } from "../api";
import { state } from "../state";
import {
  escapeHtml,
  formatDayGroupLabel,
  formatProtocolNumber,
  formatTimeHm,
  renderAccountMarkSvg,
} from "./marks";

export function renderSortIndicators(): void {
  const cols: SortBy[] = ["protocol", "sender", "date"];
  for (const col of cols) {
    const btn = document.querySelector<HTMLButtonElement>(`.col-sort[data-sort="${col}"]`);
    const ind = document.querySelector<HTMLElement>(`.sort-ind[data-ind="${col}"]`);
    const isSorted = state.sortBy === col;
    if (btn) btn.classList.toggle("is-sorted", isSorted);
    if (ind) {
      ind.textContent = isSorted ? (state.sortDir === "asc" ? "↑" : "↓") : "";
    }
  }
}

export function renderProtocolList(onSelectMessage: (id: string) => void): void {
  renderSortIndicators();
  const container = document.getElementById("protocol-list");
  if (!container) return;

  if (state.messages.length === 0) {
    const emptyMsg =
      state.accounts.length === 0
        ? "Nenhuma conta configurada ainda. Clique em <strong>Adicionar conta…</strong> para começar."
        : state.search.trim()
          ? "Nenhum e-mail encontrado para a busca atual."
          : "Nenhum e-mail nesta pasta ainda.";
    container.innerHTML = `<div class="list-empty">${emptyMsg}</div>`;
    return;
  }

  const groupByDay = state.sortBy === "date";
  let lastDayKey = "";
  const parts: string[] = [];

  for (const msg of state.messages) {
    if (groupByDay) {
      const dayLabel = formatDayGroupLabel(msg.date_iso);
      if (dayLabel !== lastDayKey) {
        lastDayKey = dayLabel;
        parts.push(`<div class="day-group-header">${escapeHtml(dayLabel)}</div>`);
      }
    }

    const selectedCls = msg.id === state.selectedMessageId ? "is-selected" : "";
    const unreadCls = msg.is_read_local ? "" : "is-unread";
    const attPill =
      msg.attachments_count > 0
        ? `<span class="row-att-pill" title="${msg.attachments_count} anexo(s)">${msg.attachments_count} anexo${msg.attachments_count > 1 ? "s" : ""}</span>`
        : "";

    parts.push(`
      <div
        class="protocol-row ${selectedCls} ${unreadCls}"
        role="option"
        aria-selected="${msg.id === state.selectedMessageId ? "true" : "false"}"
        data-message-id="${escapeHtml(msg.id)}"
      >
        <span class="row-proto">${formatProtocolNumber(msg.protocol_number)}</span>
        <span class="row-mark">${renderAccountMarkSvg(msg.provider)}</span>
        <span class="row-sender" title="${escapeHtml(msg.from_email)}">${escapeHtml(msg.from_name)}</span>
        <span class="row-content">
          <span class="row-subject-line">
            <span class="row-subject">${escapeHtml(msg.subject)}</span>
            ${attPill}
          </span>
          <span class="row-preview">${escapeHtml(msg.preview)}</span>
        </span>
        <span class="row-time">${escapeHtml(formatTimeHm(msg.date_iso))}</span>
      </div>
    `);
  }

  container.innerHTML = parts.join("");

  container.querySelectorAll<HTMLElement>(".protocol-row").forEach((row) => {
    row.onclick = () => {
      const id = row.dataset.messageId;
      if (id) onSelectMessage(id);
    };
  });
}

export function scrollSelectedRowIntoView(): void {
  const row = document.querySelector<HTMLElement>(".protocol-row.is-selected");
  row?.scrollIntoView({ block: "nearest" });
}
