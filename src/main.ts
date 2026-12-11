import { api, type FolderKind, type SortBy } from "./api";
import { setupShortcuts } from "./shortcuts";
import { state } from "./state";
import { setupAccountModal } from "./ui/accountModal";
import { renderProtocolList, scrollSelectedRowIntoView } from "./ui/protocolList";
import { isSpoofedLinkText, renderReader } from "./ui/reader";
import { renderSidebar } from "./ui/sidebar";
import { renderStatusBar } from "./ui/statusBar";

let searchDebounce: number | null = null;

async function refreshAccountsAndStatus(): Promise<void> {
  const [accounts, statuses, counts] = await Promise.all([
    api.listAccounts(),
    api.getSyncStatus(),
    api.getInboxCounts(),
  ]);
  state.accounts = accounts;
  state.statuses = statuses;
  state.counts = counts;

  if (state.accountFilter && !accounts.some((a) => a.id === state.accountFilter)) {
    state.accountFilter = null;
  }

  renderSidebar({
    onSelectFolder: (folder) => void selectFolder(folder),
    onSelectAccount: (accId) => void selectAccountFilter(accId),
    onRemoveAccount: (accId, email) => void removeAccount(accId, email),
  });
  renderStatusBar();
}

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

  renderProtocolList((id) => void selectMessage(id));
  renderReader({
    onShowImages: handleShowImages,
    onOpenAttachment: (attId) => void handleOpenAttachment(attId),
    onOpenLink: (href, text) => void handleOpenLink(href, text),
  });
}

async function refreshAll(): Promise<void> {
  await refreshAccountsAndStatus();
  await refreshMessages();
}

async function selectFolder(folder: FolderKind): Promise<void> {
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
  state.accountFilter = accountId;
  renderSidebar({
    onSelectFolder: (f) => void selectFolder(f),
    onSelectAccount: (accId) => void selectAccountFilter(accId),
    onRemoveAccount: (accId, email) => void removeAccount(accId, email),
  });
  await refreshMessages();
}

async function removeAccount(accountId: string, email: string): Promise<void> {
  const confirmed = window.confirm(
    `Remover "${email}" do Pauta?\n\nAs mensagens e credenciais locais serão removidas deste computador. Nada será alterado no servidor.`
  );
  if (!confirmed) return;
  await api.removeAccount(accountId);
  await refreshAll();
}

async function selectMessage(messageId: string): Promise<void> {
  state.selectedMessageId = messageId;
  renderProtocolList((id) => void selectMessage(id));

  try {
    const detail = await api.getMessage(messageId);
    state.selectedDetail = detail;

    // Atualiza estado local na lista sem alterar o servidor.
    const idx = state.messages.findIndex((m) => m.id === messageId);
    if (idx !== -1) {
      state.messages[idx].is_read_local = true;
      state.messages[idx].read_at_local = detail.read_at_local;
    }

    state.counts = await api.getInboxCounts();
    renderProtocolList((id) => void selectMessage(id));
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
    scrollSelectedRowIntoView();
  } catch (err) {
    console.error("Erro ao abrir mensagem:", err);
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
    const ok = window.confirm(
      `O texto do link mostra "${visibleText.trim()}", mas aponta para:\n\n${href}\n\nDeseja abrir este endereço no navegador?`
    );
    if (!ok) return;
  }
  try {
    await api.openExternalLink(href);
  } catch (err) {
    window.alert(typeof err === "string" ? err : String(err));
  }
}

async function handleOpenAttachment(attachmentId: string): Promise<void> {
  try {
    const res = await api.openAttachment(attachmentId, false);
    if (res.kind === "blocked") {
      const showInFolder = window.confirm(
        `${res.message}\n\nArquivo: ${res.filename}\n\nClique em OK para "Mostrar na pasta" ou Cancelar para fechar.`
      );
      if (showInFolder) {
        await api.revealAttachmentInFolder(res.saved_path);
      }
      return;
    }
    if (res.kind === "needs_confirmation") {
      const proceed = window.confirm(res.message);
      if (proceed) {
        await api.openAttachment(attachmentId, true);
      }
    }
  } catch (err) {
    window.alert(`Não foi possível abrir o anexo: ${String(err)}`);
  }
}

async function triggerSync(): Promise<void> {
  if (state.syncing) return;
  state.syncing = true;
  const syncBtn = document.getElementById("btn-sync") as HTMLButtonElement | null;
  if (syncBtn) {
    syncBtn.disabled = true;
    syncBtn.textContent = "Sincronizando…";
  }

  try {
    await api.syncNow();
    await refreshAll();
  } finally {
    state.syncing = false;
    if (syncBtn) {
      syncBtn.disabled = false;
      syncBtn.textContent = "Sincronizar";
    }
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
  if (state.messages.length === 0) return;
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

function setupMenus(actions: {
  openAddAccount: () => void;
  openAbout: () => void;
  focusSearch: () => void;
  clearSearch: () => void;
}): void {
  const closeAllMenus = () => {
    document.querySelectorAll<HTMLElement>(".menu-dropdown").forEach((d) => (d.hidden = true));
    document.querySelectorAll<HTMLElement>(".menu-trigger").forEach((t) => t.classList.remove("is-open"));
  };

  document.querySelectorAll<HTMLButtonElement>(".menu-trigger").forEach((trigger) => {
    trigger.onclick = (e) => {
      e.stopPropagation();
      const name = trigger.dataset.menu;
      const dd = document.querySelector<HTMLElement>(`.menu-dropdown[data-dropdown="${name}"]`);
      const wasOpen = dd ? !dd.hidden : false;
      closeAllMenus();
      if (dd && !wasOpen) {
        dd.hidden = false;
        trigger.classList.add("is-open");
      }
    };
  });

  document.addEventListener("click", closeAllMenus);

  document.querySelectorAll<HTMLButtonElement>(".menu-dropdown [data-action]").forEach((btn) => {
    btn.onclick = () => {
      const action = btn.dataset.action;
      closeAllMenus();
      switch (action) {
        case "add-account":
          actions.openAddAccount();
          break;
        case "sync-now":
          void triggerSync();
          break;
        case "quit":
          void api.window.close();
          break;
        case "focus-search":
          actions.focusSearch();
          break;
        case "clear-search":
          actions.clearSearch();
          break;
        case "sort-date":
          toggleSort("date");
          break;
        case "sort-protocol":
          toggleSort("protocol");
          break;
        case "sort-sender":
          toggleSort("sender");
          break;
        case "filter-all":
          void selectAccountFilter(null);
          break;
        case "show-about":
          actions.openAbout();
          break;
      }
    };
  });
}

async function bootstrap(): Promise<void> {
  // Controles da janela customizada
  document.getElementById("win-min")?.addEventListener("click", () => void api.window.minimize());
  document.getElementById("win-max")?.addEventListener("click", () => void api.window.toggleMaximize());
  document.getElementById("win-close")?.addEventListener("click", () => void api.window.close());

  const accountModal = setupAccountModal(async () => {
    await refreshAll();
  });

  // Modal Sobre
  const aboutBackdrop = document.getElementById("about-modal-backdrop") as HTMLElement;
  const closeAbout = () => (aboutBackdrop.hidden = true);
  const openAbout = () => {
    const vEl = document.getElementById("about-version");
    const dEl = document.getElementById("about-datadir");
    if (vEl) vEl.textContent = state.appInfo?.version || "0.1.0 (v0)";
    if (dEl) dEl.textContent = state.appInfo?.data_dir || "%APPDATA%\\Pauta";
    aboutBackdrop.hidden = false;
  };
  document.getElementById("about-modal-close")?.addEventListener("click", closeAbout);
  document.getElementById("about-ok-btn")?.addEventListener("click", closeAbout);
  aboutBackdrop.addEventListener("click", (e) => {
    if (e.target === aboutBackdrop) closeAbout();
  });

  // Botões da barra de ferramentas e lateral
  document.getElementById("btn-sync")?.addEventListener("click", () => void triggerSync());
  document.getElementById("btn-add-account")?.addEventListener("click", () => accountModal.open());
  document.getElementById("sidebar-add-btn")?.addEventListener("click", () => accountModal.open());

  // Ordenação pelas colunas do livro de protocolo
  document.querySelectorAll<HTMLButtonElement>(".col-sort").forEach((btn) => {
    btn.addEventListener("click", () => {
      const col = btn.dataset.sort as SortBy;
      toggleSort(col);
    });
  });

  // Busca local
  const searchInput = document.getElementById("search-input") as HTMLInputElement;
  const focusSearch = () => {
    searchInput.focus();
    searchInput.select();
  };
  const clearSearch = () => {
    searchInput.value = "";
    searchInput.blur();
    if (state.search !== "") {
      state.search = "";
      void refreshMessages();
    }
  };
  searchInput.addEventListener("input", () => {
    if (searchDebounce !== null) window.clearTimeout(searchDebounce);
    searchDebounce = window.setTimeout(() => {
      state.search = searchInput.value;
      void refreshMessages();
    }, 140);
  });

  setupMenus({
    openAddAccount: () => accountModal.open(),
    openAbout,
    focusSearch,
    clearSearch,
  });

  setupShortcuts({
    onNext: () => moveSelection(1),
    onPrev: () => moveSelection(-1),
    onFocusSearch: focusSearch,
    onEscape: () => {
      if (accountModal.isOpen()) {
        accountModal.close();
      } else if (!aboutBackdrop.hidden) {
        closeAbout();
      } else {
        clearSearch();
      }
    },
  });

  // Carrega dados iniciais e escuta eventos do sincronizador em segundo plano
  try {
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
