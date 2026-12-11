import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export type Provider = "hotmail" | "gmail" | "imap";
export type TlsMode = "tls" | "starttls" | "none";
export type FolderKind = "inbox" | "sent" | "archive";
export type SortBy = "date" | "protocol" | "sender";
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
  protocol_number: number;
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
  attachments_count: number;
}

export interface MessageDetail {
  id: string;
  protocol_number: number;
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
  attachments: AttachmentMeta[];
}

export interface InboxCounts {
  total: number;
  unread: number;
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
}

export type OpenAttachmentResponse =
  | { kind: "opened"; path: string }
  | { kind: "needs_confirmation"; filename: string; extension: string; message: string }
  | { kind: "blocked"; filename: string; saved_path: string; message: string };

export const api = {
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
  openAttachment: (attachmentId: string, confirmed = false) =>
    invoke<OpenAttachmentResponse>("open_attachment", { attachmentId, confirmed }),
  revealAttachmentInFolder: (savedPath: string) =>
    invoke<void>("reveal_attachment_in_folder", { savedPath }),
  openExternalLink: (url: string) =>
    invoke<void>("open_external_link", { url }),
  onSyncUpdated: (handler: () => void): Promise<UnlistenFn> =>
    listen("pauta://sync-updated", () => handler()),
  window: {
    minimize: () => getCurrentWindow().minimize(),
    toggleMaximize: () => getCurrentWindow().toggleMaximize(),
    close: () => getCurrentWindow().close(),
  },
};
