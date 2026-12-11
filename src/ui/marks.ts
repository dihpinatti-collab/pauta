import type { Provider } from "../api";

export function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

export function providerSymbolId(provider: Provider): string {
  switch (provider) {
    case "hotmail":
      return "m-outlook";
    case "gmail":
      return "m-gmail";
    case "imap":
      return "m-imap";
  }
}

export function providerLabel(provider: Provider): string {
  switch (provider) {
    case "hotmail":
      return "Outlook";
    case "gmail":
      return "Gmail";
    case "imap":
      return "IMAP";
  }
}

/**
 * Marcas das contas por FORMA (nunca por cor):
 * - quadrado preenchido = Outlook/Hotmail
 * - anel = Gmail
 * - losango vazado = IMAP
 */
export function renderAccountMark(provider: Provider): string {
  const sym = providerSymbolId(provider);
  const title = providerLabel(provider);
  return `<span class="mark" title="${title}"><svg role="img" aria-label="${title}"><use href="#${sym}"/></svg></span>`;
}

/** Número de protocolo em 4 dígitos monoespaçados (conforme DESIGN.md). */
export function formatProtocolNumber(num: number): string {
  return String(num).padStart(4, "0");
}

export function formatTimeHm(dateIso: string): string {
  const d = new Date(dateIso);
  if (Number.isNaN(d.getTime())) return "--:--";
  return d.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
}

export function formatFullDate(dateIso: string): string {
  const d = new Date(dateIso);
  if (Number.isNaN(d.getTime())) return dateIso;
  const day = String(d.getDate()).padStart(2, "0");
  const mon = String(d.getMonth() + 1).padStart(2, "0");
  const yr = d.getFullYear();
  return `${day}/${mon}/${yr} ${formatTimeHm(dateIso)}`;
}

export function formatStampDate(dateIso: string): string {
  const d = new Date(dateIso);
  if (Number.isNaN(d.getTime())) return "";
  const months = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
  const day = String(d.getDate()).padStart(2, "0");
  return `${day} ${months[d.getMonth()]} ${d.getFullYear()} · ${formatTimeHm(dateIso)}`;
}

export function formatMenuClock(now = new Date()): string {
  const weekdays = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
  const months = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];
  const wd = weekdays[now.getDay()];
  const day = String(now.getDate()).padStart(2, "0");
  const mon = months[now.getMonth()];
  const hm = now.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
  return `${wd} ${day} ${mon} · ${hm}`;
}

export function formatDayGroupLabel(dateIso: string): string {
  const d = new Date(dateIso);
  if (Number.isNaN(d.getTime())) return "Data desconhecida";

  const weekdays = ["domingo", "segunda", "terça", "quarta", "quinta", "sexta", "sábado"];
  const months = [
    "janeiro", "fevereiro", "março", "abril", "maio", "junho",
    "julho", "agosto", "setembro", "outubro", "novembro", "dezembro",
  ];

  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const target = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diffDays = Math.round((today - target) / 86_400_000);

  const detail = `${weekdays[d.getDay()]}, ${d.getDate()} de ${months[d.getMonth()]}`;
  if (diffDays === 0) return `Hoje — ${detail}`;
  if (diffDays === 1) return `Ontem — ${detail}`;
  return `${detail.charAt(0).toUpperCase()}${detail.slice(1)} de ${d.getFullYear()}`;
}

export function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1).replace(".", ",")} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1).replace(".", ",")} MB`;
}
