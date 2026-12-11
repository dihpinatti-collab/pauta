import { api, type Provider, type TlsMode } from "../api";
import { state } from "../state";

const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function setupAccountModal(onAccountAdded: () => Promise<void>): {
  open: () => void;
  close: () => void;
  isOpen: () => boolean;
} {
  const dlg = document.getElementById("dlg") as HTMLDialogElement;
  const closeBtn = document.getElementById("dlgClose") as HTMLButtonElement;
  const cancelBtn = document.getElementById("dlgCancel") as HTMLButtonElement;
  const form = document.getElementById("acctForm") as HTMLFormElement;
  const connectBtn = document.getElementById("connect") as HTMLButtonElement;

  const emInput = document.getElementById("em") as HTMLInputElement;
  const emErr = document.getElementById("emErr") as HTMLElement;
  const dispInput = document.getElementById("accDisp") as HTMLInputElement;
  const msInfo = document.getElementById("msInfo") as HTMLElement;
  const msCfgWarn = document.getElementById("msCfgWarn") as HTMLElement;
  const gmailF = document.getElementById("gmailF") as HTMLElement;
  const gmailPass = document.getElementById("gmailPass") as HTMLInputElement;
  const imapF = document.getElementById("imapF") as HTMLElement;
  const imapPass = document.getElementById("imapPass") as HTMLInputElement;
  const srvInput = document.getElementById("srv") as HTMLInputElement;
  const prtInput = document.getElementById("prt") as HTMLInputElement;
  const tlsSelect = document.getElementById("imapTls") as HTMLSelectElement;
  const smtpSrvInput = document.getElementById("smtpSrv") as HTMLInputElement;
  const smtpPrtInput = document.getElementById("smtpPrt") as HTMLInputElement;
  const smtpTlsSelect = document.getElementById("smtpTls") as HTMLSelectElement;
  const formErr = document.getElementById("formErr") as HTMLElement;

  let currentProvider: Provider = "hotmail";
  let busy = false;

  function setFormError(msg: string | null): void {
    formErr.hidden = !msg;
    formErr.textContent = msg || "";
  }

  function updateProvider(provider: Provider): void {
    currentProvider = provider;
    setFormError(null);
    emErr.hidden = true;

    msInfo.hidden = provider !== "hotmail";
    gmailF.hidden = provider !== "gmail";
    imapF.hidden = provider !== "imap";

    if (provider === "hotmail") {
      connectBtn.textContent = "Entrar com Microsoft";
      msCfgWarn.hidden = Boolean(state.appInfo?.microsoft_configured);
    } else if (provider === "gmail") {
      connectBtn.textContent = "Conectar Gmail";
    } else {
      connectBtn.textContent = "Conectar";
    }
  }

  document.querySelectorAll<HTMLInputElement>('input[name="p"]').forEach((r) => {
    r.addEventListener("change", () => updateProvider(r.value as Provider));
  });

  tlsSelect.addEventListener("change", () => {
    prtInput.value = tlsSelect.value === "starttls" ? "143" : "993";
  });
  smtpTlsSelect.addEventListener("change", () => {
    smtpPrtInput.value = smtpTlsSelect.value === "tls" ? "465" : "587";
  });

  function open(): void {
    form.reset();
    const first = document.querySelector<HTMLInputElement>('input[name="p"][value="hotmail"]');
    if (first) first.checked = true;
    updateProvider("hotmail");
    if (!dlg.open) dlg.showModal();
    emInput.focus();
  }

  function close(): void {
    if (busy) return;
    if (dlg.open) dlg.close();
    setFormError(null);
    emErr.hidden = true;
  }

  closeBtn.onclick = close;
  cancelBtn.onclick = close;

  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (busy) return;
    setFormError(null);
    emErr.hidden = true;

    const email = emInput.value.trim();
    const displayName = dispInput.value.trim();

    if (!EMAIL_RE.test(email)) {
      emErr.hidden = false;
      emInput.focus();
      return;
    }

    busy = true;
    const prevText = connectBtn.textContent;
    connectBtn.disabled = true;
    connectBtn.textContent =
      currentProvider === "hotmail" ? "Aguardando navegador…" : "Conectando…";

    try {
      if (currentProvider === "hotmail") {
        await api.startMicrosoftOAuth(email, displayName || undefined);
      } else if (currentProvider === "gmail") {
        const password = gmailPass.value.replace(/\s+/g, "");
        if (!password) throw new Error("Informe a senha de app do Google.");
        await api.addPasswordAccount({
          provider: "gmail",
          display_name: displayName || undefined,
          email,
          password,
        });
      } else {
        const host = srvInput.value.trim();
        const port = Number.parseInt(prtInput.value, 10) || 993;
        const tls = tlsSelect.value as TlsMode;
        const smtpHost = smtpSrvInput.value.trim() || undefined;
        const smtpPort = Number.parseInt(smtpPrtInput.value, 10) || 587;
        const smtpTls = smtpTlsSelect.value as TlsMode;
        const password = imapPass.value;
        if (!host) throw new Error("Informe o servidor IMAP.");
        if (!password) throw new Error("Informe a senha da conta IMAP.");
        await api.addPasswordAccount({
          provider: "imap",
          display_name: displayName || undefined,
          email,
          password,
          imap_host: host,
          imap_port: port,
          imap_tls: tls,
          smtp_host: smtpHost,
          smtp_port: smtpPort,
          smtp_tls: smtpTls,
        });
      }

      busy = false;
      connectBtn.disabled = false;
      connectBtn.textContent = prevText;
      close();
      await onAccountAdded();
    } catch (err) {
      busy = false;
      connectBtn.disabled = false;
      connectBtn.textContent = prevText;
      setFormError(typeof err === "string" ? err : err instanceof Error ? err.message : String(err));
    }
  });

  return {
    open,
    close,
    isOpen: () => dlg.open,
  };
}
