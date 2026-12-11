import type {
  Account,
  AccountSyncStatus,
  AppInfo,
  FolderKind,
  InboxCounts,
  MessageDetail,
  MessageSummary,
  SortBy,
  SortDir,
} from "./api";

export interface AppState {
  view: "mail" | "meetings";
  appInfo: AppInfo | null;
  accounts: Account[];
  statuses: AccountSyncStatus[];
  counts: InboxCounts;
  unreadByAccount: Record<string, number>;
  folder: FolderKind;
  accountFilter: string | null;
  search: string;
  sortBy: SortBy;
  sortDir: SortDir;
  messages: MessageSummary[];
  selectedMessageId: string | null;
  selectedDetail: MessageDetail | null;
  stampAnimateMessageId: string | null;
  showImagesForMessageIds: Set<string>;
  syncing: boolean;
}

export const state: AppState = {
  view: "mail",
  appInfo: null,
  accounts: [],
  statuses: [],
  counts: { total: 0, unread: 0, archived: 0 },
  unreadByAccount: {},
  folder: "inbox",
  accountFilter: null,
  search: "",
  sortBy: "date",
  sortDir: "desc",
  messages: [],
  selectedMessageId: null,
  selectedDetail: null,
  stampAnimateMessageId: null,
  showImagesForMessageIds: new Set<string>(),
  syncing: false,
};
