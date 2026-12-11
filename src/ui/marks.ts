import type { Provider } from "../api";

export function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/**
 * Marcas das contas por FORMA, nunca por cor:
 * - quadrado = Outlook/Hotmail
 * - anel = Gmail
 * - losango = IMAP
 */
export function renderAccountMarkSvg(provider: Provider, extraClass = ""): string {
  const cls = `acct-mark ${extraClass}`.trim();
  switch (provider) {
    case "hotmail":
      return `<svg class="${cls}" viewBox="0 0 12 12" role="img" aria-label="Outlook/Hotmail"><title>Outlook/Hotmail</title><rect x="2" y="2" width="8" height="8" fill="currentColor" /></svg>`;
    case "gmail":
      return `<svg class="${cls}" viewBox="0 0 12 12" role="img" aria-label="Gmail"><title>Gmail</title><circle cx="6" cy="6" r="4" fill="none" stroke="currentColor" stroke-width="1.8" /></svg>`;
    case "imap":
      return `<svg class="${cls}" viewBox="0 0 12 12" role="img" aria-label="IMAP"><title>IMAP</title><rect x="6" y="1.2" width="6.8" height="6.8" transform="rotate(45 6 1.2)" fill="currentColor" /></svg>`;
  }
}

export function formatProtocolNumber(num: number): string {
  return String(num).padStart(5, "0");
}

export function formatTimeHm(dateIso: string): string {
  const d = new Date(dateIso);
  if (Number.isNaN(d.getTime())) return "--:--";
  return d.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
}

export function formatFullDate(dateIso: string): string {
  const d = new Date(dateIso);
  if (Number.isNaN(d.getTime())) return dateIso;
  return d.toLocaleString("pt-BR", {
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function formatDayGroupLabel(dateIso: string): string {
  const d = new Date(dateIso);
  if (Number.isNaN(d.getTime())) return "Data desconhecida";

  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const target = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diffDays = Math.round((today - target) / 86_400_000);

  if (diffDays === 0) return "Hoje";
  if (diffDays === 1) return "Ontem";

  return d.toLocaleDateString("pt-BR", {
    weekday: "short",
    day: "2-digit",
    month: "2-digit",
    year: "numeric",
  });
}

export function formatFileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1).replace(".", ",")} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1).replace(".", ",")} MB`;
}
