import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export type Provider = "hotmail" | "gmail" | "imap";
export type TlsMode = "tls" | "starttls" | "none";
export type FolderKind = "inbox" | "sent" | "archive" | "trash";
export type SortBy = "date" | "sender";
export type SortDir = "asc" | "desc";

export interface Account {
  id: string;
  display_name: string;
  email: string;
  provider: Provider;
  imap_host: string;
  imap_port: number;
  imap_tls: TlsMode;
  created_at: string;
}

export interface AccountSyncStatus {
  account_id: string;
  label: string;
  provider: Provider;
  state: "ok" | "syncing" | "error" | "offline" | string;
  detail: string | null;
  last_sync_iso: string | null;
}

export interface AttachmentMeta {
  id: string;
  message_id: string;
  filename: string;
  mime_type: string;
  size_bytes: number;
}

export interface MessageSummary {
  id: string;
  account_id: string;
  account_email: string;
  provider: Provider;
  folder: FolderKind;
  from_name: string;
  from_email: string;
  subject: string;
  preview: string;
  date_iso: string;
  date_ts: number;
  is_read_local: boolean;
  read_at_local: string | null;
  replied_at_local: string | null;
  attachments_count: number;
}

export interface MessageDetail {
  id: string;
  account_id: string;
  account_email: string;
  provider: Provider;
  folder: FolderKind;
  from_name: string;
  from_email: string;
  to_addrs: string;
  cc_addrs: string;
  message_id_header: string | null;
  in_reply_to: string | null;
  references_header: string | null;
  subject: string;
  preview: string;
  date_iso: string;
  date_ts: number;
  body_text: string | null;
  body_html_blocked: string | null;
  body_html_images: string | null;
  has_remote_images: boolean;
  is_read_local: boolean;
  read_at_local: string | null;
  replied_at_local: string | null;
  attachments: AttachmentMeta[];
}

export interface InboxCounts {
  total: number;
  unread: number;
  archived: number;
}

export interface AppPreferences {
  mark_read_on_server: boolean;
  /** Abrir o painel da bandeja ao começar a gravar (ligada por padrão). */
  show_minibar: boolean;
  /** Em quantos segundos um cartão de pergunta some do painel (0 = nunca). */
  card_ttl_secs: number;
}

export interface SendOutcome {
  account_label: string;
  account_email: string;
  replied_at: string | null;
}

export interface AppInfo {
  version: string;
  data_dir: string;
  microsoft_configured: boolean;
}

export interface AddPasswordAccountPayload {
  provider: Provider;
  display_name?: string;
  email: string;
  password: string;
  imap_host?: string;
  imap_port?: number;
  imap_tls?: TlsMode;
  smtp_host?: string;
  smtp_port?: number;
  smtp_tls?: TlsMode;
}

export type OpenAttachmentResponse =
  | { kind: "opened"; path: string }
  | { kind: "needs_confirmation"; filename: string; extension: string; message: string }
  | { kind: "blocked"; filename: string; saved_path: string; message: string };

const isTauriRuntime =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>);

/* Simulação usada APENAS quando o frontend é aberto fora do Tauri (ex.: verificação visual no navegador). */
function createPreviewMock() {
  const now = new Date();
  const dayIso = (daysAgo: number, hh: number, mm: number) => {
    const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() - daysAgo, hh, mm, 0);
    return d.toISOString();
  };

  const accounts: Account[] = [
    {
      id: "sim-outlook",
      display_name: "Outlook",
      email: "diretor@escritorio.exemplo",
      provider: "hotmail",
      imap_host: "outlook.office365.com",
      imap_port: 993,
      imap_tls: "tls",
      created_at: dayIso(10, 9, 0),
    },
    {
      id: "sim-gmail",
      display_name: "Gmail",
      email: "diretor.rt@gmail.exemplo",
      provider: "gmail",
      imap_host: "imap.gmail.com",
      imap_port: 993,
      imap_tls: "tls",
      created_at: dayIso(10, 9, 5),
    },
    {
      id: "sim-imap",
      display_name: "IMAP",
      email: "contato@dominio.exemplo",
      provider: "imap",
      imap_host: "imap.dominio.exemplo",
      imap_port: 993,
      imap_tls: "tls",
      created_at: dayIso(10, 9, 10),
    },
  ];

  const details: MessageDetail[] = [
    {
      id: "m-418",
      account_id: "sim-gmail",
      account_email: "diretor.rt@gmail.exemplo",
      provider: "gmail",
      folder: "inbox",
      from_name: "Marina Lopes",
      from_email: "marina@clienteexemplo.com.br",
      to_addrs: "diretor.rt@gmail.exemplo",
      cc_addrs: "",
      message_id_header: "<418@clienteexemplo.com.br>",
      in_reply_to: null,
      references_header: null,
      subject: "Contrato de fornecimento — cláusula de reajuste com IBS/CBS",
      preview: "Segue a minuta revisada pelo nosso jurídico. Ficou pendente a cláusula 7.2, que trata do reajuste de preço quando a alíquota de IBS e CBS mudar durante a transição.",
      date_iso: dayIso(0, 14, 27),
      date_ts: Math.floor(new Date(dayIso(0, 14, 27)).getTime() / 1000),
      body_text: "Bom dia,\n\nSegue a minuta revisada pelo nosso jurídico. Ficou pendente a cláusula 7.2, que trata do reajuste de preço quando a alíquota de IBS e CBS mudar durante a transição.\n\nConseguimos falar amanhã às 10h?\n\nMarina Lopes\nCliente Exemplo Ltda",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: true,
      read_at_local: "14:32",
      replied_at_local: null,
      attachments: [
        { id: "att-418-1", message_id: "m-418", filename: "minuta_v3.pdf", mime_type: "application/pdf", size_bytes: 194560 },
      ],
    },
    {
      id: "m-417",
      account_id: "sim-outlook",
      account_email: "diretor@escritorio.exemplo",
      provider: "hotmail",
      folder: "inbox",
      from_name: "Ricardo Teixeira",
      from_email: "ricardo@escritorio.exemplo",
      to_addrs: "diretor@escritorio.exemplo",
      cc_addrs: "",
      message_id_header: "<417@escritorio.exemplo>",
      in_reply_to: null,
      references_header: null,
      subject: "Pauta do comitê de sexta",
      preview: "Incluí na pauta de sexta o item sobre split payment e o impacto no caixa dos clientes do varejo.",
      date_iso: dayIso(0, 14, 5),
      date_ts: Math.floor(new Date(dayIso(0, 14, 5)).getTime() / 1000),
      body_text: "Pessoal,\n\nIncluí na pauta de sexta o item sobre split payment e o impacto no caixa dos clientes do varejo.\n\nQualquer ajuste, me avisem até quinta.\n\nRicardo",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: false,
      read_at_local: null,
      replied_at_local: null,
      attachments: [],
    },
    {
      id: "m-416",
      account_id: "sim-imap",
      account_email: "contato@dominio.exemplo",
      provider: "imap",
      folder: "inbox",
      from_name: "Associação Comercial Exemplo",
      from_email: "eventos@acexemplo.org.br",
      to_addrs: "contato@dominio.exemplo",
      cc_addrs: "",
      message_id_header: "<416@acexemplo.org.br>",
      in_reply_to: null,
      references_header: null,
      subject: "Convite: painel sobre a transição tributária",
      preview: "Gostaríamos de contar com sua participação como painelista no encontro de 22 de janeiro, sobre o período de transição para IBS e CBS.",
      date_iso: dayIso(0, 13, 40),
      date_ts: Math.floor(new Date(dayIso(0, 13, 40)).getTime() / 1000),
      body_text: "Prezado,\n\nGostaríamos de contar com sua participação como painelista no encontro de 22 de janeiro, sobre o período de transição para IBS e CBS.\n\nAtenciosamente,\nAssociação Comercial Exemplo",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: false,
      read_at_local: null,
      replied_at_local: null,
      attachments: [],
    },
    {
      id: "m-415",
      account_id: "sim-outlook",
      account_email: "diretor@escritorio.exemplo",
      provider: "hotmail",
      folder: "inbox",
      from_name: "Fernanda Rocha",
      from_email: "fernanda@escritorio.exemplo",
      to_addrs: "diretor@escritorio.exemplo",
      cc_addrs: "",
      message_id_header: "<415@escritorio.exemplo>",
      in_reply_to: null,
      references_header: null,
      subject: "URGENTE — prazo de resposta ao cliente Exemplo Indústria",
      preview: "Precisamos devolver o parecer sobre o enquadramento dos produtos até amanhã às 12h. A equipe fechou a análise de NCM; falta sua revisão final.",
      date_iso: dayIso(0, 12, 58),
      date_ts: Math.floor(new Date(dayIso(0, 12, 58)).getTime() / 1000),
      body_text: "Diretor,\n\nPrecisamos devolver o parecer sobre o enquadramento dos produtos até amanhã às 12h. A equipe fechou a análise de NCM; falta sua revisão final.\n\nFernanda",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: false,
      read_at_local: null,
      replied_at_local: null,
      attachments: [],
    },
    {
      id: "m-414",
      account_id: "sim-gmail",
      account_email: "diretor.rt@gmail.exemplo",
      provider: "gmail",
      folder: "inbox",
      from_name: "Paulo Mendes",
      from_email: "paulo.mendes@gmail.exemplo",
      to_addrs: "diretor.rt@gmail.exemplo",
      cc_addrs: "",
      message_id_header: "<414@gmail.exemplo>",
      in_reply_to: null,
      references_header: null,
      subject: "Re: almoço na semana que vem",
      preview: "Pode ser quarta? Terça estou em viagem.",
      date_iso: dayIso(0, 11, 20),
      date_ts: Math.floor(new Date(dayIso(0, 11, 20)).getTime() / 1000),
      body_text: "Pode ser quarta? Terça estou em viagem.\n\nAbraço,\nPaulo",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: true,
      read_at_local: "11:25",
      replied_at_local: "11:42",
      attachments: [],
    },
    {
      id: "m-413",
      account_id: "sim-imap",
      account_email: "contato@dominio.exemplo",
      provider: "imap",
      folder: "inbox",
      from_name: "Contabilidade Exemplo",
      from_email: "fiscal@contabexemplo.com.br",
      to_addrs: "contato@dominio.exemplo",
      cc_addrs: "",
      message_id_header: "<413@contabexemplo.com.br>",
      in_reply_to: null,
      references_header: null,
      subject: "Planilha de créditos de PIS/COFINS — novembro",
      preview: "Segue a planilha consolidada de créditos de novembro para conferência.",
      date_iso: dayIso(0, 10, 2),
      date_ts: Math.floor(new Date(dayIso(0, 10, 2)).getTime() / 1000),
      body_text: "Bom dia,\n\nSegue a planilha consolidada de créditos de novembro para conferência.\n\nAtt.,\nEquipe Fiscal",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: true,
      read_at_local: "10:12",
      replied_at_local: null,
      attachments: [
        { id: "att-413-1", message_id: "m-413", filename: "creditos_nov.xlsx", mime_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", size_bytes: 86016 },
      ],
    },
    {
      id: "m-411",
      account_id: "sim-gmail",
      account_email: "diretor.rt@gmail.exemplo",
      provider: "gmail",
      folder: "inbox",
      from_name: "Juliana Prado",
      from_email: "juliana@clienteexemplo2.com.br",
      to_addrs: "diretor.rt@gmail.exemplo",
      cc_addrs: "",
      message_id_header: "<411@clienteexemplo2.com.br>",
      in_reply_to: null,
      references_header: null,
      subject: "Dúvida sobre o cashback na conta de luz",
      preview: "Vi uma notícia sobre devolução de imposto na conta de luz e fiquei em dúvida se vale para a nossa empresa.",
      date_iso: dayIso(1, 18, 44),
      date_ts: Math.floor(new Date(dayIso(1, 18, 44)).getTime() / 1000),
      body_text: "Olá,\n\nVi uma notícia sobre devolução de imposto na conta de luz e fiquei em dúvida se vale para a nossa empresa.\n\nObrigada,\nJuliana",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: true,
      read_at_local: "18:50",
      replied_at_local: null,
      attachments: [],
    },
    {
      id: "m-410",
      account_id: "sim-outlook",
      account_email: "diretor@escritorio.exemplo",
      provider: "hotmail",
      folder: "inbox",
      from_name: "Ricardo Teixeira",
      from_email: "ricardo@escritorio.exemplo",
      to_addrs: "diretor@escritorio.exemplo",
      cc_addrs: "",
      message_id_header: "<410@escritorio.exemplo>",
      in_reply_to: null,
      references_header: null,
      subject: "Relatório mensal de horas",
      preview: "Segue o fechamento de novembro para aprovação.",
      date_iso: dayIso(1, 17, 10),
      date_ts: Math.floor(new Date(dayIso(1, 17, 10)).getTime() / 1000),
      body_text: "Segue o fechamento de novembro para aprovação.\n\nRicardo",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: true,
      read_at_local: "17:20",
      replied_at_local: "17:25",
      attachments: [
        { id: "att-410-1", message_id: "m-410", filename: "horas_nov.pdf", mime_type: "application/pdf", size_bytes: 122880 },
      ],
    },
    {
      id: "m-409",
      account_id: "sim-imap",
      account_email: "contato@dominio.exemplo",
      provider: "imap",
      folder: "inbox",
      from_name: "Fornecedor de TI Exemplo",
      from_email: "suporte@tiexemplo.com.br",
      to_addrs: "contato@dominio.exemplo",
      cc_addrs: "",
      message_id_header: "<409@tiexemplo.com.br>",
      in_reply_to: null,
      references_header: null,
      subject: "Manutenção programada no servidor de arquivos",
      preview: "Informamos manutenção programada no servidor de arquivos no sábado, das 8h às 12h. Pode haver lentidão no acesso.",
      date_iso: dayIso(1, 15, 32),
      date_ts: Math.floor(new Date(dayIso(1, 15, 32)).getTime() / 1000),
      body_text: "Informamos manutenção programada no servidor de arquivos no sábado, das 8h às 12h. Pode haver lentidão no acesso.",
      body_html_blocked: null,
      body_html_images: null,
      has_remote_images: false,
      is_read_local: true,
      read_at_local: "15:40",
      replied_at_local: null,
      attachments: [],
    },
  ];

  const statuses: AccountSyncStatus[] = [
    { account_id: "sim-outlook", label: "Outlook", provider: "hotmail", state: "ok", detail: null, last_sync_iso: now.toISOString() },
    { account_id: "sim-gmail", label: "Gmail", provider: "gmail", state: "ok", detail: null, last_sync_iso: now.toISOString() },
    { account_id: "sim-imap", label: "IMAP", provider: "imap", state: "ok", detail: null, last_sync_iso: now.toISOString() },
  ];

  return {
    getAppInfo: async (): Promise<AppInfo> => ({
      version: "0.1.0 (v0 — prévia navegador)",
      data_dir: "%APPDATA%\\Pauta",
      microsoft_configured: false,
    }),
    listAccounts: async () => [...accounts],
    getSyncStatus: async () => [...statuses],
    syncNow: async () => [...statuses],
    addPasswordAccount: async () => {
      throw new Error("Conecte contas no aplicativo desktop Tauri.");
    },
    startMicrosoftOAuth: async () => {
      throw new Error("Login Microsoft disponível no aplicativo desktop Tauri.");
    },
    removeAccount: async () => {},
    listMessages: async (input: {
      folder: FolderKind;
      account_id: string | null;
      search: string;
      sort_by: SortBy;
      sort_dir: SortDir;
    }): Promise<MessageSummary[]> => {
      const q = input.search.trim().toLowerCase();
      let list = details.filter(
        (m) =>
          m.folder === input.folder &&
          (!input.account_id || m.account_id === input.account_id) &&
          (!q ||
            `${m.from_name} ${m.from_email} ${m.subject} ${m.body_text ?? ""}`
              .toLowerCase()
              .includes(q))
      );
      list = [...list].sort((a, b) => {
        const d =
          input.sort_by === "sender"
            ? a.from_name.localeCompare(b.from_name, "pt-BR")
            : a.date_ts - b.date_ts || a.id.localeCompare(b.id);
        return input.sort_dir === "asc" ? d : -d;
      });
      return list.map((m) => ({
        id: m.id,
        account_id: m.account_id,
        account_email: m.account_email,
        provider: m.provider,
        folder: m.folder,
        from_name: m.from_name,
        from_email: m.from_email,
        subject: m.subject,
        preview: m.preview,
        date_iso: m.date_iso,
        date_ts: m.date_ts,
        is_read_local: m.is_read_local,
        read_at_local: m.read_at_local,
        replied_at_local: m.replied_at_local,
        attachments_count: m.attachments.length,
      }));
    },
    getMessage: async (messageId: string): Promise<MessageDetail> => {
      const m = details.find((x) => x.id === messageId);
      if (!m) throw new Error("Mensagem não encontrada.");
      if (!m.is_read_local) {
        m.is_read_local = true;
        m.read_at_local = new Date().toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
      }
      return { ...m };
    },
    getInboxCounts: async (): Promise<InboxCounts> => ({
      total: details.filter((m) => m.folder === "inbox").length,
      unread: details.filter((m) => m.folder === "inbox" && !m.is_read_local).length,
      archived: details.filter((m) => m.folder === "archive").length,
    }),
    getPreferences: async (): Promise<AppPreferences> => ({ mark_read_on_server: false, show_minibar: true, card_ttl_secs: 60 }),
    setShowMinibar: async (enabled: boolean): Promise<AppPreferences> => ({ mark_read_on_server: false, show_minibar: enabled, card_ttl_secs: 60 }),
    setCardTtl: async (secs: number): Promise<AppPreferences> => ({ mark_read_on_server: false, show_minibar: true, card_ttl_secs: secs }),
    onPrefsChanged: async (_handler: (p: AppPreferences) => void) => () => {},
    setMarkReadOnServer: async (enabled: boolean): Promise<AppPreferences> => ({
      mark_read_on_server: enabled,
      show_minibar: true,
      card_ttl_secs: 60,
    }),
    sendReply: async (input: { message_id: string; to: string; subject: string; body_text: string }): Promise<SendOutcome> => {
      const m = details.find((x) => x.id === input.message_id);
      if (!m) throw new Error("Mensagem não encontrada.");
      const hm = new Date().toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
      m.replied_at_local = hm;
      return { account_label: m.provider, account_email: m.account_email, replied_at: hm };
    },
    sendForward: async (input: { message_id: string; to: string; subject: string; body_text: string }): Promise<SendOutcome> => {
      const m = details.find((x) => x.id === input.message_id);
      return { account_label: m?.provider || "IMAP", account_email: m?.account_email || "", replied_at: null };
    },
    sendNewEmail: async (input: { account_id: string; to: string; subject: string; body_text: string }): Promise<SendOutcome> => {
      const a = accounts.find((x) => x.id === input.account_id);
      return { account_label: a?.display_name || "IMAP", account_email: a?.email || "", replied_at: null };
    },
    archiveMessage: async (messageId: string) => {
      const m = details.find((x) => x.id === messageId);
      if (m) m.folder = "archive";
    },
    deleteMessage: async (messageId: string) => {
      const m = details.find((x) => x.id === messageId);
      if (m) m.folder = "trash";
    },
    openAttachment: async (): Promise<OpenAttachmentResponse> => ({ kind: "opened", path: "preview" }),
    revealAttachmentInFolder: async () => {},
    openLogsFolder: async () => {},
    openExternalLink: async () => {},
    onSyncUpdated: async (): Promise<UnlistenFn> => () => {},
    window: {
      minimize: async () => {},
      toggleMaximize: async () => {},
      close: async () => {},
      onCloseRequested: async (_handler: () => void): Promise<UnlistenFn> => () => {},
    },
  };
}

const mockApi = isTauriRuntime ? null : createPreviewMock();

export const api = mockApi ?? {
  getAppInfo: () => invoke<AppInfo>("get_app_info"),
  listAccounts: () => invoke<Account[]>("list_accounts"),
  getSyncStatus: () => invoke<AccountSyncStatus[]>("get_sync_status"),
  syncNow: () => invoke<AccountSyncStatus[]>("sync_now"),
  addPasswordAccount: (input: AddPasswordAccountPayload) =>
    invoke<Account>("add_password_account", { input }),
  startMicrosoftOAuth: (email: string, displayName?: string) =>
    invoke<Account>("start_microsoft_oauth", {
      email,
      displayName: displayName || null,
    }),
  removeAccount: (accountId: string) =>
    invoke<void>("remove_account", { accountId }),
  listMessages: (input: {
    folder: FolderKind;
    account_id: string | null;
    search: string;
    sort_by: SortBy;
    sort_dir: SortDir;
  }) => invoke<MessageSummary[]>("list_messages", { input }),
  getMessage: (messageId: string) =>
    invoke<MessageDetail>("get_message", { messageId }),
  getInboxCounts: () => invoke<InboxCounts>("get_inbox_counts"),
  getPreferences: () => invoke<AppPreferences>("get_preferences"),
  setShowMinibar: (enabled: boolean) => invoke<AppPreferences>("set_show_minibar", { enabled }),
  setCardTtl: (secs: number) => invoke<AppPreferences>("set_card_ttl", { secs }),
  /** Preferências mudaram em outra janela (ex.: prazo dos cartões, ouvido pelo painel). */
  onPrefsChanged: (handler: (p: AppPreferences) => void) => listen<AppPreferences>("pauta://prefs", (e) => handler(e.payload)),
  setMarkReadOnServer: (enabled: boolean) =>
    invoke<AppPreferences>("set_mark_read_on_server", { enabled }),
  sendReply: (input: { message_id: string; to: string; subject: string; body_text: string }) =>
    invoke<SendOutcome>("send_reply", { input }),
  sendForward: (input: { message_id: string; to: string; subject: string; body_text: string }) =>
    invoke<SendOutcome>("send_forward", { input }),
  sendNewEmail: (input: { account_id: string; to: string; subject: string; body_text: string }) =>
    invoke<SendOutcome>("send_new_email", { input }),
  archiveMessage: (messageId: string) => invoke<void>("archive_message", { messageId }),
  deleteMessage: (messageId: string) => invoke<void>("delete_message", { messageId }),
  openAttachment: (attachmentId: string, confirmed = false) =>
    invoke<OpenAttachmentResponse>("open_attachment", { attachmentId, confirmed }),
  revealAttachmentInFolder: (savedPath: string) =>
    invoke<void>("reveal_attachment_in_folder", { savedPath }),
  openLogsFolder: () => invoke<void>("open_logs_folder"),
  openExternalLink: (url: string) =>
    invoke<void>("open_external_link", { url }),
  onSyncUpdated: (handler: () => void): Promise<UnlistenFn> =>
    listen("pauta://sync-updated", () => handler()),
  window: {
    minimize: () => getCurrentWindow().minimize(),
    toggleMaximize: () => getCurrentWindow().toggleMaximize(),
    close: () => getCurrentWindow().close(),
    /** O X da barra do Windows. `listen` direto: o `onCloseRequested` do Tauri destruiria a
     *  janela depois do aviso, e aqui fechar só a esconde na bandeja. */
    onCloseRequested: (handler: () => void): Promise<UnlistenFn> =>
      getCurrentWindow().listen("tauri://close-requested", () => handler()),
  },
};
