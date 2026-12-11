import { api, type Provider, type TlsMode } from "../api";
import { state } from "../state";

const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;

export function setupAccountModal(onAccountAdded: () => Promise<void>): {
  open: () => void;
  close: () => void;
  isOpen: () => boolean;
} {
  const backdrop = document.getElementById("account-modal-backdrop") as HTMLElement;
  const closeBtn = document.getElementById("account-modal-close") as HTMLButtonElement;
  const cancelBtn = document.getElementById("account-cancel-btn") as HTMLButtonElement;
  const form = document.getElementById("account-form") as HTMLFormElement;
  const submitBtn = document.getElementById("account-submit-btn") as HTMLButtonElement;
  const errorBox = document.getElementById("account-form-error") as HTMLElement;
  const msWarn = document.getElementById("ms-config-warning") as HTMLElement;

  const sectionHotmail = document.getElementById("section-hotmail") as HTMLElement;
  const sectionGmail = document.getElementById("section-gmail") as HTMLElement;
  const sectionImap = document.getElementById("section-imap") as HTMLElement;

  const emailInput = document.getElementById("acc-email") as HTMLInputElement;
  const displayInput = document.getElementById("acc-display") as HTMLInputElement;
  const gmailPassInput = document.getElementById("acc-gmail-pass") as HTMLInputElement;
  const imapPassInput = document.getElementById("acc-imap-pass") as HTMLInputElement;
  const imapHostInput = document.getElementById("acc-imap-host") as HTMLInputElement;
  const imapPortInput = document.getElementById("acc-imap-port") as HTMLInputElement;
  const imapTlsSelect = document.getElementById("acc-imap-tls") as HTMLSelectElement;

  let currentProvider: Provider = "hotmail";
  let busy = false;

  function setError(msg: string | null): void {
    if (!msg) {
      errorBox.hidden = true;
      errorBox.textContent = "";
    } else {
      errorBox.hidden = false;
      errorBox.textContent = msg;
    }
  }

  function updateProviderUI(provider: Provider): void {
    currentProvider = provider;
    setError(null);

    document.querySelectorAll<HTMLElement>("[data-provider-card]").forEach((card) => {
      card.classList.toggle("is-selected", card.dataset.providerCard === provider);
    });

    sectionHotmail.hidden = provider !== "hotmail";
    sectionGmail.hidden = provider !== "gmail";
    sectionImap.hidden = provider !== "imap";

    if (provider === "hotmail") {
      submitBtn.textContent = "Entrar com Microsoft";
      msWarn.hidden = Boolean(state.appInfo?.microsoft_configured);
    } else if (provider === "gmail") {
      submitBtn.textContent = "Conectar Gmail";
    } else {
      submitBtn.textContent = "Conectar IMAP";
    }
  }

  document.querySelectorAll<HTMLInputElement>('input[name="provider"]').forEach((radio) => {
    radio.addEventListener("change", () => {
      updateProviderUI(radio.value as Provider);
    });
  });

  imapTlsSelect.addEventListener("change", () => {
    if (imapTlsSelect.value === "tls") imapPortInput.value = "993";
    else if (imapTlsSelect.value === "starttls") imapPortInput.value = "143";
  });

  function open(): void {
    form.reset();
    (document.querySelector('input[name="provider"][value="hotmail"]') as HTMLInputElement).checked = true;
    updateProviderUI("hotmail");
    backdrop.hidden = false;
    emailInput.focus();
  }

  function close(): void {
    if (busy) return;
    backdrop.hidden = true;
    setError(null);
  }

  closeBtn.onclick = close;
  cancelBtn.onclick = close;
  backdrop.addEventListener("click", (e) => {
    if (e.target === backdrop) close();
  });

  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    if (busy) return;
    setError(null);

    const email = emailInput.value.trim();
    const displayName = displayInput.value.trim();

    if (!EMAIL_RE.test(email)) {
      setError("Informe um endereço de e-mail válido.");
      emailInput.focus();
      return;
    }

    busy = true;
    const prevLabel = submitBtn.textContent;
    submitBtn.disabled = true;
    submitBtn.textContent =
      currentProvider === "hotmail"
        ? "Aguardando login no navegador…"
        : "Testando conexão somente leitura…";

    try {
      if (currentProvider === "hotmail") {
        await api.startMicrosoftOAuth(email, displayName || undefined);
      } else if (currentProvider === "gmail") {
        const password = gmailPassInput.value.replace(/\s+/g, "");
        if (!password) {
          throw new Error("Informe a senha de app do Google.");
        }
        await api.addPasswordAccount({
          provider: "gmail",
          display_name: displayName || undefined,
          email,
          password,
        });
      } else {
        const password = imapPassInput.value;
        const host = imapHostInput.value.trim();
        const port = Number.parseInt(imapPortInput.value, 10) || 993;
        const tls = imapTlsSelect.value as TlsMode;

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
        });
      }

      busy = false;
      submitBtn.disabled = false;
      submitBtn.textContent = prevLabel;
      close();
      await onAccountAdded();
    } catch (err) {
      busy = false;
      submitBtn.disabled = false;
      submitBtn.textContent = prevLabel;
      setError(typeof err === "string" ? err : err instanceof Error ? err.message : String(err));
    }
  });

  return {
    open,
    close,
    isOpen: () => !backdrop.hidden,
  };
}
