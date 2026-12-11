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
  appInfo: AppInfo | null;
  accounts: Account[];
  statuses: AccountSyncStatus[];
  counts: InboxCounts;
  folder: FolderKind;
  accountFilter: string | null;
  search: string;
  sortBy: SortBy;
  sortDir: SortDir;
  messages: MessageSummary[];
  selectedMessageId: string | null;
  selectedDetail: MessageDetail | null;
  showImagesForMessageIds: Set<string>;
  syncing: boolean;
}

export const state: AppState = {
  appInfo: null,
  accounts: [],
  statuses: [],
  counts: { total: 0, unread: 0 },
  folder: "inbox",
  accountFilter: null,
  search: "",
  sortBy: "date",
  sortDir: "desc",
  messages: [],
  selectedMessageId: null,
  selectedDetail: null,
  showImagesForMessageIds: new Set<string>(),
  syncing: false,
};
