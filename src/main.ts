import { api, type FolderKind, type SortBy } from "./api";
import { setupShortcuts } from "./shortcuts";
import { state } from "./state";
import { setupAccountModal } from "./ui/accountModal";
import { setupComposerModal } from "./ui/composerModal";
import {
  closeNoticeDialogAsCancel,
  isNoticeDialogOpen,
  openNoticeDialog,
  showAlertDialog,
  showBlockedAttachmentDialog,
  showConfirmAttachmentDialog,
  showSuspiciousLinkDialog,
} from "./ui/noticeDialog";
import { renderMailList, scrollSelectedRowIntoView } from "./ui/mailList";
import { isSpoofedLinkText, renderReader } from "./ui/reader";
import { renderSidebar } from "./ui/sidebar";
import { renderStatusBar } from "./ui/statusBar";
import { setupMeetings } from "./ui/meetings";
import { meetingsApi } from "./meetingsApi";
import { initToasts, showToast } from "./ui/toast";

let searchDebounce: number | null = null;
let delArmTimer: number | null = null;
let openAddAccountFn: () => void = () => {};

function disarmDelete(): void {
  if (delArmTimer !== null) {
    window.clearTimeout(delArmTimer);
    delArmTimer = null;
  }
  const delBtn = document.getElementById("del");
  const delLabel = document.getElementById("delLabel");
  delBtn?.classList.remove("armed");
  if (delLabel) delLabel.textContent = "Excluir";
}

function updateToolbarButtons(): void {
  const hasMsg = Boolean(state.selectedDetail);
  const canArchive = hasMsg && state.folder !== "archive" && state.folder !== "trash";
  const canDelete = hasMsg && state.folder !== "trash";

  (document.getElementById("reply") as HTMLButtonElement | null)!.disabled = !hasMsg;
  (document.getElementById("fwd") as HTMLButtonElement | null)!.disabled = !hasMsg;
  (document.getElementById("archive") as HTMLButtonElement | null)!.disabled = !canArchive;
  (document.getElementById("del") as HTMLButtonElement | null)!.disabled = !canDelete;

  const newBtn = document.getElementById("newEmail") as HTMLButtonElement | null;
  if (newBtn) newBtn.disabled = state.accounts.length === 0;
}

async function refreshAccountsAndStatus(): Promise<void> {
  const [accounts, statuses, counts, allInbox] = await Promise.all([
    api.listAccounts(),
    api.getSyncStatus(),
    api.getInboxCounts(),
    api.listMessages({
      folder: "inbox",
      account_id: null,
      search: "",
      sort_by: "date",
      sort_dir: "desc",
    }),
  ]);
  state.accounts = accounts;
  state.statuses = statuses;
  state.counts = counts;

  const byAcct: Record<string, number> = {};
  for (const m of allInbox) {
    if (!m.is_read_local) {
      byAcct[m.account_id] = (byAcct[m.account_id] || 0) + 1;
    }
  }
  state.unreadByAccount = byAcct;

  if (state.accountFilter && !accounts.some((a) => a.id === state.accountFilter)) {
    state.accountFilter = null;
  }

  renderSidebar({
    onSelectFolder: (folder) => void selectFolder(folder),
    onSelectAccount: (accId) => void selectAccountFilter(accId),
    onRemoveAccount: (accId, email) => void removeAccount(accId, email),
  });
  renderStatusBar();
  updateToolbarButtons();
}

let meetingsView: ReturnType<typeof setupMeetings> | null = null;

async function refreshMessages(): Promise<void> {
  state.messages = await api.listMessages({
    folder: state.folder,
    account_id: state.accountFilter,
    search: state.search,
    sort_by: state.sortBy,
    sort_dir: state.sortDir,
  });

  if (
    state.selectedMessageId &&
    !state.messages.some((m) => m.id === state.selectedMessageId)
  ) {
    state.selectedMessageId = null;
    state.selectedDetail = null;
  }

  // Na seção Reuniões a lista e a leitura pertencem a ela; a sincronização não as sobrescreve.
  if (meetingsView?.isActive()) {
    updateToolbarButtons();
    return;
  }

  renderMailList({
    onSelectMessage: (id) => void selectMessage(id),
    onClearSearch: clearSearchNow,
    onAddAccount: () => openAddAccountFn(),
  });
  renderReader({
    onShowImages: handleShowImages,
    onOpenAttachment: (attId) => void handleOpenAttachment(attId),
    onOpenLink: (href, text) => void handleOpenLink(href, text),
  });
  renderStatusBar();
  updateToolbarButtons();
}

async function refreshAll(): Promise<void> {
  await refreshAccountsAndStatus();
  await refreshMessages();
}

async function selectFolder(folder: FolderKind): Promise<void> {
  disarmDelete();
  meetingsView?.leave();
  state.folder = folder;
  state.selectedMessageId = null;
  state.selectedDetail = null;
  renderSidebar({
    onSelectFolder: (f) => void selectFolder(f),
    onSelectAccount: (accId) => void selectAccountFilter(accId),
    onRemoveAccount: (accId, email) => void removeAccount(accId, email),
  });
  await refreshMessages();
}

async function selectAccountFilter(accountId: string | null): Promise<void> {
  disarmDelete();
  meetingsView?.leave();
  state.folder = "inbox";
  state.accountFilter = accountId;
  renderSidebar({
    onSelectFolder: (f) => void selectFolder(f),
    onSelectAccount: (accId) => void selectAccountFilter(accId),
    onRemoveAccount: (accId, email) => void removeAccount(accId, email),
  });
  await refreshMessages();
}

async function removeAccount(accountId: string, email: string): Promise<void> {
  const confirmed = await openNoticeDialog({
    title: "Remover conta",
    lead: "As mensagens e credenciais locais serão removidas deste computador. Nada será alterado no servidor.",
    details: [{ label: "Conta", value: email }],
    safeLabel: "Cancelar",
    actionLabel: "Remover conta",
    actionStyle: "danger",
  });
  if (!confirmed) return;
  await api.removeAccount(accountId);
  await refreshAll();
  showToast(`Conta ${email} removida do Pauta.`);
}

async function selectMessage(messageId: string, openReadingOnNarrow = true): Promise<void> {
  disarmDelete();
  const summary = state.messages.find((m) => m.id === messageId);
  const wasUnread = summary ? !summary.is_read_local : false;

  state.selectedMessageId = messageId;
  if (wasUnread) {
    state.stampAnimateMessageId = messageId;
  }

  try {
    const detail = await api.getMessage(messageId);
    state.selectedDetail = detail;

    if (summary) {
      summary.is_read_local = true;
      summary.read_at_local = detail.read_at_local;
      if (wasUnread && state.unreadByAccount[summary.account_id]) {
        state.unreadByAccount[summary.account_id] = Math.max(
          0,
          state.unreadByAccount[summary.account_id] - 1
        );
      }
    }

    state.counts = await api.getInboxCounts();

    if (openReadingOnNarrow) {
      document.getElementById("body")?.classList.add("reading");
      const backBtn = document.getElementById("back");
      if (backBtn) backBtn.dataset.on = "1";
    }

    renderMailList({
      onSelectMessage: (id) => void selectMessage(id),
      onClearSearch: clearSearchNow,
      onAddAccount: () => openAddAccountFn(),
    });
    renderReader({
      onShowImages: handleShowImages,
      onOpenAttachment: (attId) => void handleOpenAttachment(attId),
      onOpenLink: (href, text) => void handleOpenLink(href, text),
    });
    renderSidebar({
      onSelectFolder: (f) => void selectFolder(f),
      onSelectAccount: (accId) => void selectAccountFilter(accId),
      onRemoveAccount: (accId, email) => void removeAccount(accId, email),
    });
    renderStatusBar();
    updateToolbarButtons();
    scrollSelectedRowIntoView();
    meetingsView?.decorateMail(detail.id, detail.from_email);
  } catch (err) {
    console.error("Erro ao abrir mensagem:", err);
  }
}

async function moveSelected(target: "archive" | "trash"): Promise<void> {
  const id = state.selectedMessageId;
  if (!id) return;

  const idx = state.messages.findIndex((m) => m.id === id);
  const nextId = state.messages[idx + 1]?.id || state.messages[idx - 1]?.id || null;
  const row = document.querySelector<HTMLElement>(`.row[data-id="${CSS.escape(id)}"]`);

  try {
    if (target === "archive") {
      await api.archiveMessage(id);
    } else {
      await api.deleteMessage(id);
    }

    if (row) {
      row.classList.add("gone");
      await new Promise((r) => window.setTimeout(r, 200));
    }

    state.selectedMessageId = nextId;
    state.selectedDetail = null;
    await refreshAll();
    if (nextId && state.messages.some((m) => m.id === nextId)) {
      await selectMessage(nextId);
    }
    showToast(target === "archive" ? "E-mail arquivado no servidor." : "E-mail movido para a Lixeira.");
  } catch (err) {
    await showAlertDialog(
      target === "archive" ? "Não foi possível arquivar" : "Não foi possível mover para a Lixeira",
      typeof err === "string" ? err : String(err)
    );
  }
}

function handleShowImages(messageId: string): void {
  state.showImagesForMessageIds.add(messageId);
  renderReader({
    onShowImages: handleShowImages,
    onOpenAttachment: (attId) => void handleOpenAttachment(attId),
    onOpenLink: (href, text) => void handleOpenLink(href, text),
  });
}

async function handleOpenLink(href: string, visibleText: string): Promise<void> {
  if (isSpoofedLinkText(visibleText, href)) {
    const ok = await showSuspiciousLinkDialog(visibleText, href);
    if (!ok) return;
  }
  try {
    await api.openExternalLink(href);
  } catch (err) {
    await showAlertDialog("Link bloqueado", typeof err === "string" ? err : String(err));
  }
}

async function handleOpenAttachment(attachmentId: string): Promise<void> {
  try {
    const res = await api.openAttachment(attachmentId, false);
    if (res.kind === "blocked") {
      const showInFolder = await showBlockedAttachmentDialog(res.filename, res.message);
      if (showInFolder) {
        await api.revealAttachmentInFolder(res.saved_path);
      }
      return;
    }
    if (res.kind === "needs_confirmation") {
      const proceed = await showConfirmAttachmentDialog(res.filename, res.extension, res.message);
      if (proceed) {
        await api.openAttachment(attachmentId, true);
      }
    }
  } catch (err) {
    await showAlertDialog(
      "Não foi possível abrir o anexo",
      typeof err === "string" ? err : String(err)
    );
  }
}

async function triggerSync(): Promise<void> {
  if (state.syncing) return;
  state.syncing = true;
  const syncBtn = document.getElementById("syncBtn") as HTMLButtonElement | null;
  const syncLabel = document.getElementById("syncLabel");
  if (syncBtn) syncBtn.disabled = true;
  if (syncLabel) syncLabel.textContent = "Sincronizando…";

  try {
    await api.syncNow();
    await refreshAll();
  } finally {
    state.syncing = false;
    if (syncBtn) syncBtn.disabled = false;
    if (syncLabel) syncLabel.textContent = "Sincronizar";
  }
}

function toggleSort(col: SortBy): void {
  if (state.sortBy === col) {
    state.sortDir = state.sortDir === "desc" ? "asc" : "desc";
  } else {
    state.sortBy = col;
    state.sortDir = col === "sender" ? "asc" : "desc";
  }
  void refreshMessages();
}

function moveSelection(delta: number): void {
  if (meetingsView?.isActive()) {
    meetingsView.move(delta);
    return;
  }
  if (state.view !== "mail" || state.messages.length === 0) return;
  const currentIdx = state.messages.findIndex((m) => m.id === state.selectedMessageId);
  let nextIdx: number;
  if (currentIdx === -1) {
    nextIdx = delta > 0 ? 0 : state.messages.length - 1;
  } else {
    nextIdx = Math.max(0, Math.min(state.messages.length - 1, currentIdx + delta));
  }
  const target = state.messages[nextIdx];
  if (target && target.id !== state.selectedMessageId) {
    void selectMessage(target.id);
  }
}

function clearSearchNow(): void {
  if (meetingsView?.isActive()) {
    meetingsView.clearSearch();
    (document.getElementById("q") as HTMLInputElement | null)?.blur();
    return;
  }
  const q = document.getElementById("q") as HTMLInputElement | null;
  if (q) {
    q.value = "";
    q.blur();
  }
  if (state.search !== "") {
    state.search = "";
    void refreshMessages();
  }
}

function setupMenus(actions: {
  openNewEmail: () => void;
  openAddAccount: () => void;
  openPrefs: () => void;
  openAbout: () => void;
  focusSearch: () => void;
  meetings: (action: string) => void;
}): void {
  const closeMenus = () => {
    document.querySelectorAll<HTMLElement>(".menu-pop").forEach((d) => (d.hidden = true));
    document.querySelectorAll<HTMLElement>(".menubar .m").forEach((t) => t.classList.remove("is-open"));
  };

  document.querySelectorAll<HTMLButtonElement>(".menubar [data-menu]").forEach((trigger) => {
    trigger.onclick = (e) => {
      e.stopPropagation();
      const name = trigger.dataset.menu;
      const pop = document.querySelector<HTMLElement>(`.menu-pop[data-dropdown="${name}"]`);
      const wasOpen = pop ? !pop.hidden : false;
      closeMenus();
      if (pop && !wasOpen) {
        pop.hidden = false;
        trigger.classList.add("is-open");
      }
    };
  });

  document.addEventListener("click", closeMenus);

  document.querySelectorAll<HTMLButtonElement>(".menu-pop [data-action]").forEach((btn) => {
    btn.onclick = () => {
      const action = btn.dataset.action;
      closeMenus();
      switch (action) {
        case "new-email":
          actions.openNewEmail();
          break;
        case "new-meeting":
          meetingsView?.openNewMeeting();
          break;
        case "add-account":
          actions.openAddAccount();
          break;
        case "open-prefs":
          actions.openPrefs();
          break;
        case "sync-now":
          void triggerSync();
          break;
        case "quit":
          void (async () => {
            await meetingsView?.flush().catch(() => {});
            await api.window.close();
          })();
          break;
        case "focus-search":
          actions.focusSearch();
          break;
        case "clear-search":
          clearSearchNow();
          break;
        case "sort-date":
          toggleSort("date");
          break;
        case "sort-sender":
          toggleSort("sender");
          break;
        case "mail-inbox":
          void selectAccountFilter(null);
          break;
        case "win-min":
          void api.window.minimize();
          break;
        case "win-max":
          void api.window.toggleMaximize();
          break;
        case "open-logs":
          api.openLogsFolder().catch((err) =>
            showAlertDialog("Pasta de logs", typeof err === "string" ? err : String(err)),
          );
          break;
        case "show-about":
          actions.openAbout();
          break;
        case "show-shortcuts":
          void openNoticeDialog({
            title: "Atalhos de teclado",
            lead: "Valem na Entrada e em Reuniões, fora dos campos de texto.",
            details: [
              { label: "J ou ↓", value: "Próximo item da lista" },
              { label: "K ou ↑", value: "Item anterior" },
              { label: "/", value: "Buscar na seção aberta" },
              { label: "Esc", value: "Limpar a busca ou fechar a janela aberta" },
              { label: "E", value: "Arquivar o e-mail (só na Entrada)" },
              { label: "Delete", value: "Excluir o e-mail ou a reunião aberta (pede confirmação)" },
              { label: "Ctrl+N", value: "Nova gravação" },
              { label: "Ctrl+,", value: "Preferências" },
            ],
            safeLabel: "Fechar",
          });
          break;
        default:
          if (action?.startsWith("meet-")) actions.meetings(action);
      }
    };
  });
}

async function bootstrap(): Promise<void> {
  initToasts();
  // Antes de fechar, grava a ata que ainda está sendo digitada.
  document.getElementById("win-close")?.addEventListener("click", () => {
    void (async () => {
      await meetingsView?.flush().catch(() => {});
      await api.window.close();
    })();
  });
  document.getElementById("win-max")?.addEventListener("click", () => void api.window.toggleMaximize());

  document.getElementById("back")?.addEventListener("click", () => {
    document.getElementById("body")?.classList.remove("reading");
    const backBtn = document.getElementById("back");
    if (backBtn) delete backBtn.dataset.on;
  });

  const accountModal = setupAccountModal(async () => {
    await refreshAll();
    showToast("Conta conectada. Os e-mails dela entram na caixa a partir de agora.");
  });
  openAddAccountFn = () => accountModal.open();

  const composerModal = setupComposerModal(async (toastText) => {
    await refreshAll();
    showToast(toastText);
  });

  const openNewEmail = () => {
    if (state.accounts.length === 0) {
      accountModal.open();
      return;
    }
    composerModal.open({ kind: "new", accounts: state.accounts });
  };

  meetingsView = setupMeetings({
    onEnter: () => {
      disarmDelete();
      state.selectedMessageId = null;
      state.selectedDetail = null;
      updateToolbarButtons();
      renderSidebar({
        onSelectFolder: (f) => void selectFolder(f),
        onSelectAccount: (accId) => void selectAccountFilter(accId),
        onRemoveAccount: (accId, email) => void removeAccount(accId, email),
      });
    },
    openMail: (messageId) => {
      void (async () => {
        await selectAccountFilter(null);
        if (!state.messages.some((m) => m.id === messageId)) {
          showToast("E-mail não está na Entrada (pode ter sido arquivado).");
          return;
        }
        await selectMessage(messageId);
      })();
    },
    openDraft: (draft, onSent) => {
      if (state.accounts.length === 0) {
        accountModal.open();
        return;
      }
      composerModal.open({ kind: "new", accounts: state.accounts, draft, onSent });
    },
    toast: showToast,
    alert: (title, text) => void showAlertDialog(title, text),
    openPrefs: () => void openPrefs(),
  });

  // Preferências (marcar como lido no servidor — desligada por padrão)
  const prefsDlg = document.getElementById("prefsDlg") as HTMLDialogElement;
  const prefCheckbox = document.getElementById("prefMarkReadServer") as HTMLInputElement;
  const prefMinibar = document.getElementById("prefShowMinibar") as HTMLInputElement;
  const prefCardTtl = document.getElementById("prefCardTtl") as HTMLSelectElement;
  const closePrefs = () => {
    if (prefsDlg.open) prefsDlg.close();
  };
  const openPrefs = async () => {
    try {
      const prefs = await api.getPreferences();
      prefCheckbox.checked = prefs.mark_read_on_server;
      prefMinibar.checked = prefs.show_minibar;
      prefCardTtl.value = String(prefs.card_ttl_secs);
    } catch {
      prefCheckbox.checked = false;
      prefMinibar.checked = true;
      prefCardTtl.value = "60";
    }
    if (!prefsDlg.open) prefsDlg.showModal();
  };
  prefCheckbox.addEventListener("change", () => {
    void api.setMarkReadOnServer(prefCheckbox.checked);
  });
  prefMinibar.addEventListener("change", () => {
    void api.setShowMinibar(prefMinibar.checked);
  });
  prefCardTtl.addEventListener("change", () => {
    void api.setCardTtl(Number(prefCardTtl.value));
  });
  document.getElementById("prefsClose")?.addEventListener("click", closePrefs);
  document.getElementById("prefsOk")?.addEventListener("click", closePrefs);
  document.getElementById("prefsTranscription")?.addEventListener("click", () => {
    closePrefs();
    meetingsView?.openTranscription();
  });
  document.getElementById("prefsOpenAi")?.addEventListener("click", () => {
    closePrefs();
    meetingsView?.openOpenAi();
  });

  // Diálogo Sobre
  const aboutDlg = document.getElementById("aboutDlg") as HTMLDialogElement;
  const closeAbout = () => {
    if (aboutDlg.open) aboutDlg.close();
  };
  const openAbout = () => {
    const v = document.getElementById("aboutVer");
    const d = document.getElementById("aboutDir");
    if (v) v.textContent = state.appInfo?.version || "0.2.0 (v1)";
    if (d) d.textContent = state.appInfo?.data_dir || "%APPDATA%\\Pauta";
    if (!aboutDlg.open) aboutDlg.showModal();
  };
  document.getElementById("aboutClose")?.addEventListener("click", closeAbout);
  document.getElementById("aboutOk")?.addEventListener("click", closeAbout);

  // Ações da barra de ferramentas (v1)
  document.getElementById("reply")?.addEventListener("click", () => {
    if (state.selectedDetail) composerModal.open({ kind: "reply", message: state.selectedDetail });
  });
  document.getElementById("fwd")?.addEventListener("click", () => {
    if (state.selectedDetail) composerModal.open({ kind: "forward", message: state.selectedDetail });
  });
  document.getElementById("archive")?.addEventListener("click", () => void moveSelected("archive"));
  document.getElementById("newEmail")?.addEventListener("click", openNewEmail);
  document.getElementById("secMail")?.addEventListener("click", () => {
    if (meetingsView?.isActive()) void selectAccountFilter(null);
  });
  document.getElementById("secMeet")?.addEventListener("click", () => void meetingsView?.enter("all"));
  document.getElementById("newMeeting")?.addEventListener("click", () => meetingsView?.openNewMeeting());

  // "Nova gravação" pedida de fora da janela abre aqui o Preparar; "Revisar" no painel abre a reunião.
  void meetingsApi.onOpenNewMeeting((mode) => meetingsView?.openNewMeeting(mode ?? undefined));
  void meetingsApi.onOpenMeeting((id) => meetingsView?.openMeeting(id));
  // "Fila" no menu da bandeja abre a Fila de trabalhos.
  void meetingsApi.onOpenDrawer(() => meetingsView?.openQueue());
  // "Sair" na bandeja com gravação em andamento.
  void meetingsApi.onConfirmQuit(async () => {
    const ok = await openNoticeDialog({
      title: "Sair do Pauta",
      lead: "Há uma gravação em andamento. Sair encerra a gravação; o que já foi gravado fica salvo neste computador.",
      details: [],
      safeLabel: "Continuar gravando",
      actionLabel: "Encerrar e sair",
      actionStyle: "danger",
    });
    if (ok) await meetingsApi.quitApp().catch(() => {});
  });
  document.getElementById("syncBtn")?.addEventListener("click", () => void triggerSync());
  document.getElementById("addAcct")?.addEventListener("click", () => accountModal.open());

  // Excluir exige 2º clique (armado por 3 segundos) e move para Lixeira
  document.getElementById("del")?.addEventListener("click", () => {
    if (!state.selectedMessageId) return;
    if (delArmTimer === null) {
      document.getElementById("del")?.classList.add("armed");
      const lbl = document.getElementById("delLabel");
      if (lbl) lbl.textContent = "Confirmar exclusão";
      delArmTimer = window.setTimeout(disarmDelete, 3000);
      return;
    }
    disarmDelete();
    void moveSelected("trash");
  });

  document.querySelectorAll<HTMLButtonElement>(".list-head [data-sort]").forEach((btn) => {
    btn.addEventListener("click", () => {
      toggleSort(btn.dataset.sort as SortBy);
    });
  });

  const qInput = document.getElementById("q") as HTMLInputElement;
  const focusSearch = () => {
    qInput.focus();
    qInput.select();
  };
  qInput.addEventListener("input", () => {
    if (searchDebounce !== null) window.clearTimeout(searchDebounce);
    searchDebounce = window.setTimeout(() => {
      if (meetingsView?.isActive()) {
        meetingsView.setSearch(qInput.value);
        return;
      }
      state.search = qInput.value;
      void refreshMessages();
    }, 140);
  });

  setupMenus({
    openNewEmail,
    openAddAccount: () => accountModal.open(),
    openPrefs: () => void openPrefs(),
    openAbout,
    focusSearch,
    meetings: (action) => {
      if (action === "meet-all") void meetingsView?.enter("all");
      else if (action === "meet-pending") void meetingsView?.enter("pending");
      else if (action === "meet-queue") meetingsView?.openQueue();
      else if (action === "meet-norms") meetingsView?.openNorms();
      else if (action === "meet-training") meetingsView?.openTraining();
      else if (action === "meet-openai") meetingsView?.openOpenAi();
      else if (action === "meet-delete") meetingsView?.deleteCurrent();
    },
  });

  setupShortcuts({
    onNext: () => moveSelection(1),
    onPrev: () => moveSelection(-1),
    onArchive: () => {
      if (meetingsView?.isActive()) {
        showToast("Arquivar vale só para e-mails.");
        return;
      }
      if (state.selectedMessageId && state.folder !== "archive" && state.folder !== "trash") {
        void moveSelected("archive");
      }
    },
    onFocusSearch: focusSearch,
    onNewRecording: () => meetingsView?.openNewMeeting(),
    onPrefs: () => void openPrefs(),
    onDelete: () => {
      if (meetingsView?.isMeetingOpen()) {
        meetingsView.deleteCurrent();
        return;
      }
      const del = document.getElementById("del") as HTMLButtonElement | null;
      if (del && !del.disabled) del.click();
    },
    onEscape: () => {
      if (isNoticeDialogOpen()) closeNoticeDialogAsCancel();
      else if (composerModal.isOpen()) composerModal.close();
      else if (accountModal.isOpen()) accountModal.close();
      else if (prefsDlg.open) closePrefs();
      else if (aboutDlg.open) closeAbout();
      else {
        disarmDelete();
        clearSearchNow();
      }
    },
  });

  window.setInterval(() => renderStatusBar(), 30_000);

  try {
    // O Pauta abre em Reuniões.
    await meetingsView.enter("all");
    state.appInfo = await api.getAppInfo();
    await refreshAll();
    await api.onSyncUpdated(() => {
      void refreshAll();
    });
  } catch (err) {
    console.error("Falha ao inicializar Pauta:", err);
  }
}

void bootstrap();
