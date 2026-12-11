import { state } from "../state";
import {
  escapeHtml,
  formatFileSize,
  formatFullDate,
  formatStampDayOnly,
  formatTimeHm,
  providerLabel,
  renderAccountMark,
} from "./marks";

export function isSpoofedLinkText(visibleText: string, href: string): boolean {
  const text = visibleText.trim();
  if (!text) return false;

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
  const readEl = document.getElementById("read");
  if (!readEl) return;

  const m = state.selectedDetail;
  if (!m) {
    readEl.innerHTML = `<div class="none">Selecione um e-mail.</div>`;
    return;
  }

  const animateStamp = state.stampAnimateMessageId === m.id;
  // Regra "The One Strike Rule": anima o carimbo apenas na primeira abertura da mensagem não lida.
  if (animateStamp) {
    state.stampAnimateMessageId = null;
  }

  const imagesAllowed = state.showImagesForMessageIds.has(m.id);
  const showImagesBanner = m.body_text === null && m.has_remote_images && !imagesAllowed;

  const acctLabel = providerLabel(m.provider);
  const stampTime = formatTimeHm(m.date_iso);
  const stampDay = formatStampDayOnly(m.date_iso);
  const lidoLine = m.read_at_local ? `<span class="lido">Lido ${escapeHtml(m.read_at_local)}</span>` : "";

  const ccRow = m.cc_addrs ? `<dt>Cc</dt><dd>${escapeHtml(m.cc_addrs)}</dd>` : "";

  const imagesBannerHtml = showImagesBanner
    ? `
      <div class="images-banner">
        <span>Imagens remotas bloqueadas por privacidade.</span>
        <button id="btn-show-images" class="btn primary" type="button">Mostrar imagens</button>
      </div>
    `
    : "";

  let bodyHtml: string;
  if (m.body_text !== null) {
    bodyHtml = `<div class="text">${escapeHtml(m.body_text)}</div>`;
  } else {
    const safeHtml = imagesAllowed
      ? m.body_html_images || m.body_html_blocked || ""
      : m.body_html_blocked || "";
    bodyHtml = `<div class="email-html-body">${safeHtml}</div>`;
  }

  const attHtml =
    m.attachments.length > 0
      ? `
        <div class="att" aria-label="Anexos">
          ${m.attachments
            .map(
              (a) => `
                <button type="button" data-attachment-id="${escapeHtml(a.id)}" title="Abrir anexo">
                  <svg class="i"><use href="#i-clip"/></svg>
                  <span>${escapeHtml(a.filename)}</span>
                  <span class="att-sz num">${escapeHtml(formatFileSize(a.size_bytes))}</span>
                </button>
              `
            )
            .join("")}
        </div>
      `
      : "";

  readEl.innerHTML = `
    <div class="read-inner scroll">
      <div class="head-wrap">
        <div>
          <h3>${escapeHtml(m.subject)}</h3>
          <dl class="meta">
            <dt>De</dt><dd>${escapeHtml(m.from_name)}${m.from_email && m.from_email !== m.from_name ? ` &lt;${escapeHtml(m.from_email)}&gt;` : ""}</dd>
            <dt>Para</dt><dd>${escapeHtml(m.to_addrs || m.account_email)}</dd>
            ${ccRow}
            <dt>Conta</dt><dd><span style="display:inline-flex;align-items:center;gap:6px">${renderAccountMark(m.provider)}<span>${escapeHtml(acctLabel)} · ${escapeHtml(m.account_email)}</span></span></dd>
            <dt>Data</dt><dd class="num">${escapeHtml(formatFullDate(m.date_iso))}</dd>
          </dl>
        </div>
        <div class="stamp${animateStamp ? " press" : ""}" aria-label="Carimbo de recebimento">
          Recebido<b>${escapeHtml(stampTime)}</b>${escapeHtml(stampDay)}<br />${escapeHtml(acctLabel)}${lidoLine}
        </div>
      </div>
      ${imagesBannerHtml}
      ${bodyHtml}
      ${attHtml}
    </div>
  `;

  document.getElementById("btn-show-images")?.addEventListener("click", () => {
    callbacks.onShowImages(m.id);
  });

  readEl.querySelectorAll<HTMLButtonElement>("[data-attachment-id]").forEach((btn) => {
    btn.onclick = () => {
      const id = btn.dataset.attachmentId;
      if (id) callbacks.onOpenAttachment(id);
    };
  });

  const htmlBody = readEl.querySelector<HTMLElement>(".email-html-body");
  if (htmlBody) {
    const interceptLink = (e: MouseEvent) => {
      const anchor = (e.target as HTMLElement | null)?.closest<HTMLAnchorElement>("a[href]");
      if (!anchor) return;
      e.preventDefault();
      e.stopPropagation();
      const href = anchor.getAttribute("href") || "";
      if (!href || href.startsWith("#")) return;
      callbacks.onOpenLink(href, anchor.textContent || "");
    };
    htmlBody.addEventListener("click", interceptLink);
    htmlBody.addEventListener("auxclick", interceptLink);
  }
}
