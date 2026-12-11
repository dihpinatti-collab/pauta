import { state } from "../state";
import {
  escapeHtml,
  formatFileSize,
  formatFullDate,
  formatProtocolNumber,
  renderAccountMarkSvg,
} from "./marks";

export function isSpoofedLinkText(visibleText: string, href: string): boolean {
  const text = visibleText.trim();
  if (!text) return false;

  // Detecta se o texto visível parece uma URL ou domínio (ex.: "https://receita.gov.br" ou "www.banco.com.br").
  const looksLikeUrl = /^(https?:\/\/|www\.|[a-z0-9-]+\.[a-z]{2,}(\/|$))/i.test(text);
  if (!looksLikeUrl) return false;

  try {
    const normalizedText = /^https?:\/\//i.test(text) ? text : `https://${text}`;
    const textUrl = new URL(normalizedText);
    const realUrl = new URL(href);
    const normHost = (h: string) => h.toLowerCase().replace(/^www\./, "");
    return normHost(textUrl.hostname) !== normHost(realUrl.hostname);
  } catch {
    return false;
  }
}

export function renderReader(callbacks: {
  onShowImages: (messageId: string) => void;
  onOpenAttachment: (attachmentId: string) => void;
  onOpenLink: (href: string, visibleText: string) => void;
}): void {
  const pane = document.getElementById("reader-pane");
  if (!pane) return;

  const detail = state.selectedDetail;
  if (!detail) {
    pane.innerHTML = `
      <div class="reader-empty">
        <p class="reader-empty-title">Nenhum e-mail selecionado</p>
        <p class="reader-empty-sub">Use <code>j</code>/<code>k</code> ou as setas para navegar no livro de protocolo.</p>
      </div>
    `;
    return;
  }

  const imagesAllowed = state.showImagesForMessageIds.has(detail.id);
  const showImagesBanner =
    detail.body_text === null && detail.has_remote_images && !imagesAllowed;

  const readStamp = detail.read_at_local
    ? `<span class="stamp-read" title="Registrado somente no cache local (v0 não altera o servidor)">LIDO ${escapeHtml(detail.read_at_local)}</span>`
    : "";

  const ccRow = detail.cc_addrs
    ? `<span class="meta-label">Cc</span><span class="meta-value">${escapeHtml(detail.cc_addrs)}</span>`
    : "";

  const imagesBannerHtml = showImagesBanner
    ? `
      <div class="images-banner">
        <span>Imagens remotas bloqueadas por privacidade.</span>
        <button id="btn-show-images" class="btn-primary" type="button">Mostrar imagens</button>
      </div>
    `
    : "";

  // Preferência estrita por text/plain; HTML limpo com ammonia somente quando não há text/plain.
  let bodyHtml: string;
  if (detail.body_text !== null) {
    bodyHtml = `<pre class="email-plain-body">${escapeHtml(detail.body_text)}</pre>`;
  } else {
    const safeHtml = imagesAllowed
      ? detail.body_html_images || detail.body_html_blocked || ""
      : detail.body_html_blocked || "";
    bodyHtml = `<div class="email-html-body">${safeHtml}</div>`;
  }

  const attachmentsHtml =
    detail.attachments.length > 0
      ? `
        <section class="reader-attachments" aria-label="Anexos">
          <h3 class="attachments-title">Anexos (${detail.attachments.length})</h3>
          <div class="attachments-grid">
            ${detail.attachments
              .map(
                (att) => `
                  <button
                    class="attachment-chip"
                    type="button"
                    data-attachment-id="${escapeHtml(att.id)}"
                    title="Abrir anexo com o programa padrão do Windows"
                  >
                    <span>${escapeHtml(att.filename)}</span>
                    <span class="attachment-size">${escapeHtml(formatFileSize(att.size_bytes))}</span>
                  </button>
                `
              )
              .join("")}
          </div>
        </section>
      `
      : "";

  pane.innerHTML = `
    <header class="reader-header">
      <div class="reader-stamps">
        <span class="stamp-received">RECEBIDO Nº ${formatProtocolNumber(detail.protocol_number)}</span>
        <div class="stamp-right">
          ${readStamp}
          <span class="reader-account-tag">
            ${renderAccountMarkSvg(detail.provider)}
            <span>${escapeHtml(detail.account_email)}</span>
          </span>
        </div>
      </div>

      <h1 class="reader-subject">${escapeHtml(detail.subject)}</h1>

      <div class="reader-meta">
        <span class="meta-label">De</span>
        <span class="meta-value">${escapeHtml(detail.from_name)}${detail.from_email && detail.from_email !== detail.from_name ? ` &lt;${escapeHtml(detail.from_email)}&gt;` : ""}</span>
        <span class="meta-label">Para</span>
        <span class="meta-value">${escapeHtml(detail.to_addrs || detail.account_email)}</span>
        ${ccRow}
        <span class="meta-label">Data</span>
        <span class="meta-value">${escapeHtml(formatFullDate(detail.date_iso))}</span>
      </div>
    </header>

    ${imagesBannerHtml}

    <div class="reader-body">
      ${bodyHtml}
    </div>

    ${attachmentsHtml}
  `;

  const showImgBtn = document.getElementById("btn-show-images");
  if (showImgBtn) {
    showImgBtn.onclick = () => callbacks.onShowImages(detail.id);
  }

  pane.querySelectorAll<HTMLButtonElement>("[data-attachment-id]").forEach((btn) => {
    btn.onclick = () => {
      const id = btn.dataset.attachmentId;
      if (id) callbacks.onOpenAttachment(id);
    };
  });

  // Único listener delegado em .email-html-body para interceptar cliques em links.
  const htmlBody = pane.querySelector<HTMLElement>(".email-html-body");
  if (htmlBody) {
    htmlBody.addEventListener("click", (e) => {
      const anchor = (e.target as HTMLElement | null)?.closest<HTMLAnchorElement>("a[href]");
      if (!anchor) return;
      e.preventDefault();
      e.stopPropagation();
      const href = anchor.getAttribute("href") || "";
      if (!href || href.startsWith("#")) return;
      callbacks.onOpenLink(href, anchor.textContent || "");
    });
  }
}
