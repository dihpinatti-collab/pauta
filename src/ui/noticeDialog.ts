import { escapeHtml } from "./marks";

export interface NoticeDetailRow {
  label: string;
  value: string;
}

export interface NoticeDialogOptions {
  title: string;
  lead: string;
  details?: NoticeDetailRow[];
  safeLabel: string;
  actionLabel?: string;
  actionStyle?: "primary" | "default" | "danger";
}

let activeResolver: ((confirmed: boolean) => void) | null = null;
let wired = false;

function finish(result: boolean): void {
  const dlg = document.getElementById("noticeDlg") as HTMLDialogElement | null;
  if (dlg?.open) dlg.close();
  const resolve = activeResolver;
  activeResolver = null;
  if (resolve) resolve(result);
}

function ensureWired(): void {
  if (wired) return;
  wired = true;

  const dlg = document.getElementById("noticeDlg") as HTMLDialogElement;
  const closeBtn = document.getElementById("noticeClose") as HTMLButtonElement;
  const safeBtn = document.getElementById("noticeSafeBtn") as HTMLButtonElement;
  const actionBtn = document.getElementById("noticeActionBtn") as HTMLButtonElement;

  closeBtn.addEventListener("click", () => finish(false));
  safeBtn.addEventListener("click", () => finish(false));
  actionBtn.addEventListener("click", () => finish(true));

  // Esc fecha o diálogo e sempre conta como cancelar.
  dlg.addEventListener("cancel", (e) => {
    e.preventDefault();
    finish(false);
  });
}

export function isNoticeDialogOpen(): boolean {
  const dlg = document.getElementById("noticeDlg") as HTMLDialogElement | null;
  return Boolean(dlg?.open);
}

export function closeNoticeDialogAsCancel(): void {
  if (isNoticeDialogOpen()) finish(false);
}

/**
 * Abre o diálogo nativo do Pauta (DESIGN.md) com foco inicial garantido no botão seguro
 * (Cancelar ou Fechar). Retorna `true` somente quando o usuário clica no botão de ação.
 */
export function openNoticeDialog(opts: NoticeDialogOptions): Promise<boolean> {
  ensureWired();
  if (activeResolver) {
    finish(false);
  }

  const dlg = document.getElementById("noticeDlg") as HTMLDialogElement;
  const titleEl = document.getElementById("noticeTitle") as HTMLElement;
  const leadEl = document.getElementById("noticeLead") as HTMLElement;
  const detailsEl = document.getElementById("noticeDetails") as HTMLElement;
  const safeBtn = document.getElementById("noticeSafeBtn") as HTMLButtonElement;
  const actionBtn = document.getElementById("noticeActionBtn") as HTMLButtonElement;

  titleEl.textContent = opts.title;
  leadEl.textContent = opts.lead;

  if (opts.details && opts.details.length > 0) {
    detailsEl.hidden = false;
    detailsEl.innerHTML = opts.details
      .map(
        (row) => `
          <div class="notice-detail-row">
            <span class="notice-detail-label">${escapeHtml(row.label)}</span>
            <span class="notice-mono">${escapeHtml(row.value)}</span>
          </div>
        `
      )
      .join("");
  } else {
    detailsEl.hidden = true;
    detailsEl.innerHTML = "";
  }

  safeBtn.textContent = opts.safeLabel;

  if (opts.actionLabel) {
    actionBtn.hidden = false;
    actionBtn.textContent = opts.actionLabel;
    actionBtn.className =
      opts.actionStyle === "danger"
        ? "btn danger"
        : opts.actionStyle === "default"
          ? "btn"
          : "btn primary";
  } else {
    actionBtn.hidden = true;
  }

  return new Promise<boolean>((resolve) => {
    activeResolver = resolve;
    // Reabre para voltar ao topo da camada superior, acima de qualquer modal aberto depois.
    if (dlg.open) dlg.close();
    dlg.showModal();
    // Foco começa sempre no botão seguro (Cancelar ou Fechar).
    safeBtn.focus();
  });
}

export function showBlockedAttachmentDialog(filename: string, message: string): Promise<boolean> {
  return openNoticeDialog({
    title: "Anexo bloqueado",
    lead: message,
    details: [{ label: "Arquivo", value: filename }],
    safeLabel: "Fechar",
    actionLabel: "Mostrar na pasta",
    actionStyle: "default",
  });
}

export function showConfirmAttachmentDialog(
  filename: string,
  extension: string,
  message: string
): Promise<boolean> {
  return openNoticeDialog({
    title: "Confirmar abertura de anexo",
    lead: message,
    details: [
      { label: "Arquivo", value: filename },
      { label: "Extensão", value: `.${extension}` },
    ],
    safeLabel: "Cancelar",
    actionLabel: "Abrir mesmo assim",
    actionStyle: "primary",
  });
}

export function showSuspiciousLinkDialog(visibleText: string, realHref: string): Promise<boolean> {
  return openNoticeDialog({
    title: "Confira o endereço antes de abrir",
    lead: "O texto visível do link não corresponde ao endereço real de destino.",
    details: [
      { label: "Texto do link", value: visibleText.trim() },
      { label: "Endereço real", value: realHref },
    ],
    safeLabel: "Cancelar",
    actionLabel: "Abrir no navegador",
    actionStyle: "primary",
  });
}

export function showAlertDialog(title: string, message: string): Promise<boolean> {
  return openNoticeDialog({
    title,
    lead: message,
    safeLabel: "Fechar",
  });
}
