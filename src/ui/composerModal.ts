import { api, type Account, type MessageDetail } from "../api";
import { providerLabel } from "./marks";

export type ComposeMode =
  | { kind: "reply"; message: MessageDetail }
  | { kind: "forward"; message: MessageDetail }
  | {
      kind: "new";
      accounts: Account[];
      draft?: { to: string; subject: string; body: string; account_id?: string };
      /** Chamado só depois do envio bem-sucedido (nunca ao cancelar). */
      onSent?: () => Promise<void> | void;
    };

export function setupComposerModal(onSent: (toastText: string) => Promise<void>): {
  open: (mode: ComposeMode) => void;
  close: () => void;
  isOpen: () => boolean;
} {
  const dlg = document.getElementById("compose") as HTMLDialogElement;
  const titleEl = document.getElementById("cTitle") as HTMLElement;
  const closeBtn = document.getElementById("cClose") as HTMLButtonElement;
  const cancelBtn = document.getElementById("cCancel") as HTMLButtonElement;
  const sendBtn = document.getElementById("cSend") as HTMLButtonElement;

  const fromFixedRow = document.getElementById("cFromFixedRow") as HTMLElement;
  const fromFixedEl = document.getElementById("cFrom") as HTMLElement;
  const fromSelectRow = document.getElementById("cFromSelectRow") as HTMLElement;
  const fromSelect = document.getElementById("cFromSelect") as HTMLSelectElement;

  const toInput = document.getElementById("cTo") as HTMLInputElement;
  const subjInput = document.getElementById("cSubj") as HTMLInputElement;
  const attInfo = document.getElementById("cAttInfo") as HTMLElement;
  const bodyArea = document.getElementById("cBody") as HTMLTextAreaElement;
  const noteEl = document.getElementById("cNote") as HTMLElement;
  const errEl = document.getElementById("cErr") as HTMLElement;

  let activeMode: ComposeMode | null = null;
  let sending = false;

  function setError(msg: string | null): void {
    errEl.hidden = !msg;
    errEl.textContent = msg || "";
  }

  function isValidRecipientToken(raw: string): boolean {
    const trimmed = raw.trim();
    if (!trimmed) return false;
    const angleMatch = trimmed.match(/<([^<>\s@]+@[^<>\s@]+\.[^<>\s@]+)>$/);
    const addr = angleMatch ? angleMatch[1] : trimmed;
    return /^[^\s@<>]+@[^\s@<>]+\.[^\s@<>]+$/.test(addr);
  }

  function hasValidRecipients(raw: string): boolean {
    const parts = raw
      .split(/[,;]/)
      .map((p) => p.trim())
      .filter((p) => p.length > 0);
    return parts.length > 0 && parts.every(isValidRecipientToken);
  }

  function updateSendButtonState(): void {
    // Regra absoluta v1: Enviar fica desativado com corpo vazio ou sem destinatário válido.
    const bodyOk = bodyArea.value.trim().length > 0;
    const toOk = hasValidRecipients(toInput.value);
    sendBtn.disabled = sending || !bodyOk || !toOk;
  }

  bodyArea.addEventListener("input", updateSendButtonState);
  toInput.addEventListener("input", updateSendButtonState);

  // Bloqueia explicitamente qualquer atalho de teclado (ex.: Ctrl+Enter) para garantir
  // que NUNCA haja caminho de envio sem clique explícito em Enviar.
  bodyArea.addEventListener("keydown", (e) => {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
    }
  });

  function open(mode: ComposeMode): void {
    activeMode = mode;
    sending = false;
    setError(null);
    attInfo.hidden = true;
    attInfo.textContent = "";
    bodyArea.value = "";

    if (mode.kind === "reply") {
      const m = mode.message;
      titleEl.textContent = "Responder";
      fromFixedRow.hidden = false;
      fromSelectRow.hidden = true;
      fromFixedEl.textContent = `${providerLabel(m.provider)} · ${m.account_email}`;
      toInput.value = m.from_email || m.from_name;
      const cleanSubj = m.subject.replace(/^(re|res):\s*/i, "");
      subjInput.value = `Re: ${cleanSubj}`;
      noteEl.textContent =
        "Sai pela mesma conta em que o e-mail chegou. Nada é enviado sem o seu clique em Enviar.";
    } else if (mode.kind === "forward") {
      const m = mode.message;
      titleEl.textContent = "Encaminhar";
      fromFixedRow.hidden = false;
      fromSelectRow.hidden = true;
      fromFixedEl.textContent = `${providerLabel(m.provider)} · ${m.account_email}`;
      toInput.value = "";
      const cleanSubj = m.subject.replace(/^(fwd|enc):\s*/i, "");
      subjInput.value = `Fwd: ${cleanSubj}`;
      noteEl.textContent =
        "Sai pela mesma conta em que o e-mail chegou. Nada é enviado sem o seu clique em Enviar.";
      if (m.attachments.length > 0) {
        attInfo.hidden = false;
        attInfo.textContent = `Anexos originais incluídos (${m.attachments.length}): ${m.attachments
          .map((a) => a.filename)
          .join(", ")}`;
      }
    } else {
      titleEl.textContent = "Novo e-mail";
      fromFixedRow.hidden = true;
      fromSelectRow.hidden = false;
      fromSelect.innerHTML = mode.accounts
        .map(
          (a) =>
            `<option value="${a.id}">${providerLabel(a.provider)} · ${a.email}</option>`
        )
        .join("");
      const fromId = mode.draft?.account_id;
      if (fromId && mode.accounts.some((a) => a.id === fromId)) fromSelect.value = fromId;
      toInput.value = mode.draft?.to ?? "";
      subjInput.value = mode.draft?.subject ?? "";
      bodyArea.value = mode.draft?.body ?? "";
      noteEl.textContent = mode.draft
        ? "Rascunho montado a partir da reunião. Revise antes; nada é enviado sem o seu clique em Enviar."
        : "Sai pela conta escolhida acima. Nada é enviado sem o seu clique em Enviar.";
    }

    updateSendButtonState();
    if (!dlg.open) dlg.showModal();

    if (mode.kind === "reply") {
      bodyArea.focus();
    } else {
      toInput.focus();
    }
  }

  function close(): void {
    if (sending) return;
    if (dlg.open) dlg.close();
    activeMode = null;
    setError(null);
  }

  closeBtn.onclick = close;
  cancelBtn.onclick = close;

  // ÚNICO caminho de envio em todo o aplicativo: clique explícito do usuário no botão Enviar.
  sendBtn.onclick = async () => {
    if (!activeMode || sending || sendBtn.disabled) return;
    if (!bodyArea.value.trim()) return;

    sending = true;
    setError(null);
    sendBtn.textContent = "Enviando…";
    updateSendButtonState();

    try {
      let toastMsg: string;
      if (activeMode.kind === "reply") {
        const res = await api.sendReply({
          message_id: activeMode.message.id,
          to: toInput.value.trim(),
          subject: subjInput.value.trim(),
          body_text: bodyArea.value,
        });
        toastMsg = `Resposta enviada pela conta ${res.account_label} (${res.account_email}).`;
      } else if (activeMode.kind === "forward") {
        const res = await api.sendForward({
          message_id: activeMode.message.id,
          to: toInput.value.trim(),
          subject: subjInput.value.trim(),
          body_text: bodyArea.value,
        });
        toastMsg = `E-mail encaminhado pela conta ${res.account_label} (${res.account_email}).`;
      } else {
        const res = await api.sendNewEmail({
          account_id: fromSelect.value,
          to: toInput.value.trim(),
          subject: subjInput.value.trim(),
          body_text: bodyArea.value,
        });
        toastMsg = `E-mail enviado pela conta ${res.account_label} (${res.account_email}).`;
      }

      sending = false;
      sendBtn.textContent = "Enviar";
      if (dlg.open) dlg.close();
      const sentMode = activeMode;
      activeMode = null;
      if (sentMode?.kind === "new" && sentMode.onSent) await sentMode.onSent();
      await onSent(toastMsg);
    } catch (err) {
      // Se falhar, o rascunho permanece aberto com o texto intacto e erro claro em português.
      sending = false;
      sendBtn.textContent = "Enviar";
      updateSendButtonState();
      setError(typeof err === "string" ? err : err instanceof Error ? err.message : String(err));
    }
  };

  return {
    open,
    close,
    isOpen: () => dlg.open,
  };
}
