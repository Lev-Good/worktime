import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  BackupCheck,
  BackupHealth,
  Bootstrap,
  BudgetForecastRow,
  Client,
  Expense,
  ExpenseInput,
  LockStatus,
  LocalBackup,
  ClientInput,
  Dashboard,
  DriveFile,
  DriveStatus,
  EntriesPage,
  Entry,
  EntryInput,
  ImportSummary,
  NotificationItem,
  Payment,
  PaymentInput,
  PaymentSettlement,
  Profile,
  ProfileInput,
  Project,
  ProjectInput,
  Report,
  SearchHit,
  Settings,
  TimerSnapshot,
  UpdateInfo,
} from "./types";

export { listen };

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  dashboard: () => invoke<Dashboard>("dashboard"),

  clients: () => invoke<Client[]>("list_clients"),
  saveClient: (client: ClientInput) => invoke<Client>("save_client", { client }),
  deleteClient: (id: string) => invoke<void>("delete_client", { id }),

  projects: () => invoke<Project[]>("list_projects"),
  saveProject: (project: ProjectInput) => invoke<Project>("save_project", { project }),
  deleteProject: (id: string) => invoke<void>("delete_project", { id }),

  entries: (params: {
    from?: string;
    to?: string;
    clientId?: string | null;
    projectId?: string | null;
    tag?: string | null;
    search?: string | null;
    limit?: number;
    offset?: number;
  }) => invoke<EntriesPage>("list_entries", params),
  startTimer: (projectId: string | null, description = "", parallel = false) =>
    invoke<TimerSnapshot>("start_timer", { projectId, description, parallel }),
  stopTimer: (id?: string | null) => invoke<TimerSnapshot>("stop_timer", { id: id ?? null }),
  pauseTimer: (id?: string | null) => invoke<TimerSnapshot>("pause_timer", { id: id ?? null }),
  resumeTimer: (id?: string | null) => invoke<TimerSnapshot>("resume_timer", { id: id ?? null }),
  runningTimers: () => invoke<Entry[]>("running_timers"),
  searchAll: (query: string) => invoke<SearchHit[]>("search_all", { query }),
  continueLast: () => invoke<TimerSnapshot>("continue_last_entry"),
  saveEntry: (entry: EntryInput) => invoke<void>("save_entry", { entry }),
  deleteEntry: (id: string) => invoke<void>("delete_entry", { id }),
  restoreEntry: (id: string) => invoke<void>("restore_entry", { id }),
  setEntryPaid: (id: string, paid: boolean) => invoke<void>("set_entry_paid", { id, paid }),

  report: (from: string, to: string) => invoke<Report>("report", { from, to }),
  exportReport: (from: string, to: string) =>
    invoke<string>("export_report_csv", { from, to }),
  exportPayments: (from: string, to: string) =>
    invoke<string>("export_payments_csv", { from, to }),
  restoreBackup: (json: string) => invoke<string>("restore_backup", { json }),
  importEntries: (raw: string) => invoke<ImportSummary>("import_entries_csv", { raw }),

  expenses: () => invoke<Expense[]>("list_expenses"),
  saveExpense: (expense: ExpenseInput) => invoke<string>("save_expense", { expense }),
  deleteExpense: (id: string) => invoke<void>("delete_expense", { id }),
  restoreExpense: (id: string) => invoke<void>("restore_expense", { id }),
  budgetForecast: () => invoke<BudgetForecastRow[]>("budget_forecast"),
  backupHealth: () => invoke<BackupHealth>("backup_health"),

  lockStatus: () => invoke<LockStatus>("lock_status"),
  unlock: (password: string) => invoke<boolean>("unlock", { password }),
  setPassword: (current: string, password: string, hint: string) =>
    invoke<void>("set_password", { current, password, hint }),
  clearPassword: (current: string) => invoke<void>("clear_password", { current }),

  log: (level: string, message: string) => invoke<void>("frontend_log", { level, message }),
  openLogs: () => invoke<void>("open_logs"),
  exportDiagnostics: (note: string) => invoke<string>("export_diagnostics", { note }),

  payments: () => invoke<Payment[]>("list_payments"),
  savePayment: (payment: PaymentInput) =>
    invoke<PaymentSettlement>("save_payment", { payment }),
  deletePayment: (id: string) => invoke<void>("delete_payment", { id }),
  restorePayment: (id: string) => invoke<void>("restore_payment", { id }),

  notifications: () => invoke<NotificationItem[]>("list_notifications"),
  markNotification: (id: string, read: boolean) =>
    invoke<void>("mark_notification", { id, read }),
  clearNotifications: () => invoke<void>("clear_notifications"),

  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  saveProfile: (profile: ProfileInput) => invoke<Profile>("save_profile", { profile }),
  deleteProfile: (id: string) => invoke<void>("delete_profile", { id }),
  switchProfile: (id: string) => invoke<void>("switch_profile", { id }),

  setFloating: (visible: boolean) => invoke<boolean>("set_floating", { visible }),
  timer: () => invoke<TimerSnapshot>("timer"),

  checkUpdates: (force = false) => invoke<UpdateInfo>("check_updates", { force }),
  downloadUpdate: (url: string, signatureUrl: string | null) =>
    invoke<string>("download_update", { url, signatureUrl }),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  backupLocal: () => invoke<string>("backup_local"),
  localBackups: () => invoke<LocalBackup[]>("list_local_backups"),
  verifyBackup: (name: string) => invoke<BackupCheck>("verify_local_backup", { name }),
  restoreLocalBackup: (name: string) => invoke<string>("restore_local_backup", { name }),
  showMain: (view?: string) => invoke<void>("show_main", { view: view ?? null }),
  quit: () => invoke<void>("quit_app"),

  driveStatus: () => invoke<DriveStatus>("gdrive_status"),
  driveConnect: (clientId: string, clientSecret: string) =>
    invoke<DriveStatus>("gdrive_connect", { clientId, clientSecret }),
  driveDisconnect: () => invoke<void>("gdrive_disconnect"),
  driveBackup: () => invoke<DriveStatus>("gdrive_backup"),
  driveFiles: () => invoke<DriveFile[]>("gdrive_backups"),
  driveRestore: (fileId: string) => invoke<void>("gdrive_restore", { fileId }),
};

export function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return "אירעה שגיאה לא צפויה";
}
