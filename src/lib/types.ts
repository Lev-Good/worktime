export type Profile = {
  id: string;
  name: string;
  hourlyRate: number;
  currency: string;
  color: string;
  isActive: boolean;
  createdAt: string;
  totalSeconds: number;
};

export type Client = {
  id: string;
  profileId: string;
  name: string;
  contact: string;
  email: string;
  phone: string;
  address: string;
  notes: string;
  hourlyRate: number | null;
  /** Empty when the client is billed in the profile's currency. */
  currency: string;
  /** How many base-currency units one unit of `currency` is worth. */
  currencyRate: number;
  archived: boolean;
  createdAt: string;
  totalSeconds: number;
  unpaidAmount: number;
  /** When the oldest unpaid billable entry of this client started. */
  oldestUnpaidAt: string | null;
};

export type Project = {
  id: string;
  profileId: string;
  clientId: string | null;
  clientName: string | null;
  name: string;
  description: string;
  status: string;
  hourlyRate: number | null;
  budget: number | null;
  color: string;
  archived: boolean;
  createdAt: string;
  totalSeconds: number;
  unpaidAmount: number;
  lastUsedAt: string | null;
};

export type Entry = {
  id: string;
  profileId: string;
  projectId: string | null;
  projectName: string | null;
  clientId: string | null;
  clientName: string | null;
  description: string;
  startedAt: string;
  endedAt: string | null;
  durationSec: number;
  pausedSec: number;
  /** Set while a manual pause is open; the clock is frozen but the entry is still running. */
  pausedAt: string | null;
  tag: string;
  rate: number;
  amount: number;
  billable: boolean;
  paid: boolean;
};

export type EntriesPage = {
  entries: Entry[];
  total: number;
  totalSeconds: number;
  totalAmount: number;
  hasMore: boolean;
};

export type Payment = {
  id: string;
  profileId: string;
  clientId: string | null;
  clientName: string | null;
  projectId: string | null;
  projectName: string | null;
  amount: number;
  currency: string;
  rateToBase: number;
  /** The amount converted to the profile's currency, which totals add up. */
  baseAmount: number;
  method: string;
  note: string;
  paidAt: string;
  createdAt: string;
};

export type Expense = {
  id: string;
  profileId: string;
  projectId: string | null;
  projectName: string | null;
  clientId: string | null;
  clientName: string | null;
  category: string;
  description: string;
  amount: number;
  spentAt: string;
  billable: boolean;
  createdAt: string;
};

export type ExpenseInput = {
  id?: string | null;
  projectId: string | null;
  clientId: string | null;
  category: string;
  description: string;
  amount: number;
  spentAt: string;
};

export type BudgetForecastRow = {
  projectId: string;
  name: string;
  budget: number;
  spent: number;
  projected: number;
  state: "safe" | "watch" | "over" | "unset";
  daysUntilOver: number | null;
};

export type LocalBackup = {
  name: string;
  /** `30/11/2026 12:00`, empty when the name carries no timestamp. */
  createdAt: string;
  size: number;
};

export type BackupCheck = {
  schema: number;
  exportedAt: string;
  profiles: number;
  clients: number;
  projects: number;
  entries: number;
  payments: number;
  expenses: number;
};

export type BackupHealth = {
  enabled: boolean;
  driveConnected: boolean;
  lastBackupAt: string;
  hoursSince: number | null;
};

export type LockStatus = {
  enabled: boolean;
  locked: boolean;
  hint: string;
};

export type PaymentSettlement = {
  settled: number;
  uncovered: number;
};

export type ImportSummary = {
  imported: number;
  skipped: number;
  clientsCreated: number;
  projectsCreated: number;
};

export type SearchHit = {
  /** `entry`, `client`, `project`, `expense` or `payment`. */
  kind: string;
  id: string;
  title: string;
  subtitle: string;
  date: string;
  /** The screen that opens when the hit is chosen. */
  view: string;
};

export type NotificationItem = {
  id: string;
  title: string;
  body: string;
  kind: string;
  createdAt: string;
  read: boolean;
};

export type TimerSnapshot = {
  active: Entry | null;
  elapsedSec: number;
  running: boolean;
  paused: boolean;
  projectName: string | null;
  clientName: string | null;
  description: string;
  rate: number;
};

export type SummaryRow = {
  key: string;
  label: string;
  seconds: number;
  earnings: number;
  color: string | null;
};

export type Report = {
  from: string;
  to: string;
  totalSeconds: number;
  billableSeconds: number;
  totalEarnings: number;
  paidEarnings: number;
  unpaidEarnings: number;
  totalExpenses: number;
  profit: number;
  entryCount: number;
  byDay: SummaryRow[];
  byClient: SummaryRow[];
  byProject: SummaryRow[];
  byTag: SummaryRow[];
};

export type DayStat = { date: string; label: string; seconds: number };

export type Dashboard = {
  todaySeconds: number;
  weekSeconds: number;
  monthSeconds: number;
  todayEarnings: number;
  weekEarnings: number;
  unpaidTotal: number;
  paidTotal: number;
  todayExpenses: number;
  monthEarnings: number;
  monthExpenses: number;
  monthProfit: number;
  entriesToday: number;
  activeProjects: number;
  activeClients: number;
  weekDays: DayStat[];
};

export type Settings = Record<string, string>;

export type Bootstrap = {
  version: string;
  settings: Settings;
  profiles: Profile[];
  activeProfileId: string;
  timer: TimerSnapshot;
  floatingVisible: boolean;
  autostartEnabled: boolean;
};

export type UpdateAsset = {
  name: string;
  url: string;
  size: number;
  /** The published minisign signature, or null when the release was not signed. */
  signatureUrl: string | null;
};

export type UpdateInfo = {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  title: string;
  notes: string;
  pageUrl: string;
  publishedAt: string;
  assets: UpdateAsset[];
};

export type DriveFile = { id: string; name: string; createdAt: string; size: number };

export type DriveStatus = {
  configured: boolean;
  connected: boolean;
  account: string;
  folderId: string;
  lastBackupAt: string;
  files: DriveFile[];
};

export type ClientInput = {
  id?: string | null;
  name: string;
  contact: string;
  email: string;
  phone: string;
  address: string;
  notes: string;
  hourlyRate: number | null;
  currency: string;
  currencyRate: number;
  archived: boolean;
};

export type ProjectInput = {
  id?: string | null;
  name: string;
  clientId: string | null;
  description: string;
  status: string;
  hourlyRate: number | null;
  budget: number | null;
  color: string;
  archived: boolean;
};

export type EntryInput = {
  id?: string | null;
  projectId: string | null;
  description: string;
  tag: string;
  startedAt: string;
  endedAt: string;
  billable: boolean;
  paid: boolean;
};

export type PaymentInput = {
  id?: string | null;
  clientId: string | null;
  projectId: string | null;
  amount: number;
  currency: string;
  rateToBase: number | null;
  method: string;
  note: string;
  paidAt: string;
  markEntriesPaid: boolean;
};

export type ProfileInput = {
  id?: string | null;
  name: string;
  hourlyRate: number;
  currency?: string;
  color?: string;
};
