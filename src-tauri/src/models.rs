use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub hourly_rate: f64,
    pub currency: String,
    pub color: String,
    pub is_active: bool,
    pub created_at: String,
    pub total_seconds: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    pub id: String,
    pub profile_id: String,
    pub name: String,
    pub contact: String,
    pub email: String,
    pub phone: String,
    pub address: String,
    pub notes: String,
    pub hourly_rate: Option<f64>,
    /// The currency this client is billed in. Empty means "same as the profile".
    pub currency: String,
    /// How many base-currency units one unit of `currency` is worth, as agreed when the
    /// client was set up. 1.0 means the same currency.
    pub currency_rate: f64,
    pub archived: bool,
    pub created_at: String,
    pub total_seconds: i64,
    pub unpaid_amount: f64,
    /// When the oldest still-unpaid billable entry of this client started. `None` when the
    /// client owes nothing, and the UI uses it to say how long a debt has been open.
    pub oldest_unpaid_at: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub profile_id: String,
    pub client_id: Option<String>,
    pub client_name: Option<String>,
    pub name: String,
    pub description: String,
    pub status: String,
    pub hourly_rate: Option<f64>,
    pub budget: Option<f64>,
    pub color: String,
    pub archived: bool,
    pub created_at: String,
    pub total_seconds: i64,
    pub unpaid_amount: f64,
    pub last_used_at: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub profile_id: String,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub client_id: Option<String>,
    pub client_name: Option<String>,
    pub description: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_sec: i64,
    /// Seconds inside the entry that were not charged: the machine was asleep or the user
    /// was away. Shown so a shorter duration is explained instead of mysterious.
    pub paused_sec: i64,
    /// Set while a manual pause is open. A paused entry is still the running one, but its
    /// clock is frozen and the time it covers is not charged.
    pub paused_at: Option<String>,
    /// Free-form work type (פיתוח / פגישות / אדמין), empty when none was chosen.
    pub tag: String,
    pub rate: f64,
    pub amount: f64,
    pub billable: bool,
    pub paid: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EntriesPage {
    pub entries: Vec<Entry>,
    /// Every entry matching the filters, not just the rows in this page.
    pub total: i64,
    pub total_seconds: i64,
    pub total_amount: f64,
    pub has_more: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Payment {
    pub id: String,
    pub profile_id: String,
    pub client_id: Option<String>,
    pub client_name: Option<String>,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub amount: f64,
    pub currency: String,
    /// How many base units one unit of `currency` was worth when the payment was recorded.
    pub rate_to_base: f64,
    /// The payment converted to the profile's currency, which is what totals add up.
    pub base_amount: f64,
    pub method: String,
    pub note: String,
    pub paid_at: String,
    pub created_at: String,
}

/// How much of a payment was actually applied to entries, so the form can say what was left
/// over instead of leaving the user to wonder why the debt did not drop by the whole amount.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PaymentSettlement {
    pub settled: f64,
    pub uncovered: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct NotificationItem {
    pub id: String,
    pub title: String,
    pub body: String,
    pub kind: String,
    pub created_at: String,
    pub read: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TimerSnapshot {
    pub active: Option<Entry>,
    pub elapsed_sec: i64,
    pub running: bool,
    /// A paused timer is running (the entry is open) but its clock is frozen.
    pub paused: bool,
    pub project_name: Option<String>,
    pub client_name: Option<String>,
    pub description: String,
    pub rate: f64,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SummaryRow {
    pub key: String,
    pub label: String,
    pub seconds: i64,
    pub earnings: f64,
    pub color: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub from: String,
    pub to: String,
    pub total_seconds: i64,
    pub billable_seconds: i64,
    pub total_earnings: f64,
    pub paid_earnings: f64,
    pub unpaid_earnings: f64,
    /// Money that went out in the same range, so the report can show profit.
    pub total_expenses: f64,
    pub profit: f64,
    pub entry_count: i64,
    pub by_day: Vec<SummaryRow>,
    pub by_client: Vec<SummaryRow>,
    pub by_project: Vec<SummaryRow>,
    /// Hours and money per work type, so "how much of the week is actually billable" is a
    /// number instead of a feeling.
    pub by_tag: Vec<SummaryRow>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DayStat {
    pub date: String,
    pub label: String,
    pub seconds: i64,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Dashboard {
    pub today_seconds: i64,
    pub week_seconds: i64,
    pub month_seconds: i64,
    pub today_earnings: f64,
    pub week_earnings: f64,
    pub unpaid_total: f64,
    pub paid_total: f64,
    pub today_expenses: f64,
    pub month_earnings: f64,
    pub month_expenses: f64,
    /// What is left of the month's income after the month's expenses.
    pub month_profit: f64,
    pub entries_today: i64,
    pub active_projects: i64,
    pub active_clients: i64,
    pub week_days: Vec<DayStat>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Expense {
    pub id: String,
    pub profile_id: String,
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub client_id: Option<String>,
    pub client_name: Option<String>,
    pub category: String,
    pub description: String,
    pub amount: f64,
    pub spent_at: String,
    pub billable: bool,
    pub created_at: String,
}

/// One project's budget, projected to the end of the month at the current pace.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BudgetForecastRow {
    pub project_id: String,
    pub name: String,
    pub budget: f64,
    pub spent: f64,
    pub projected: f64,
    /// `safe`, `watch` or `over`.
    pub state: String,
    pub days_until_over: Option<i64>,
}

/// Whether the data is actually being backed up, so the home screen can say so instead of
/// leaving the user to hope.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BackupHealth {
    pub enabled: bool,
    pub drive_connected: bool,
    /// Empty when no backup has ever run.
    pub last_backup_at: String,
    pub hours_since: Option<i64>,
}

/// The state of the app lock, as the lock screen needs it: on, locked, and the hint.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LockStatus {
    pub enabled: bool,
    pub locked: bool,
    pub hint: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub version: String,
    pub settings: std::collections::HashMap<String, String>,
    pub profiles: Vec<Profile>,
    pub active_profile_id: String,
    pub timer: TimerSnapshot,
    pub floating_visible: bool,
    pub autostart_enabled: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAsset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// The URL of the minisign signature published next to the installer, when the release
    /// attached one. Without it the installer is offered as a manual download only.
    pub signature_url: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub title: String,
    pub notes: String,
    pub page_url: String,
    pub published_at: String,
    pub assets: Vec<UpdateAsset>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub size: u64,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DriveStatus {
    pub configured: bool,
    pub connected: bool,
    pub account: String,
    pub folder_id: String,
    pub last_backup_at: String,
    pub files: Vec<DriveFile>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientInput {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub contact: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub hourly_rate: Option<f64>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub currency_rate: Option<f64>,
    #[serde(default)]
    pub archived: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInput {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub hourly_rate: Option<f64>,
    #[serde(default)]
    pub budget: Option<f64>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub archived: bool,
}

/// What a CSV import did, so the settings screen can report skipped rows too.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub imported: i64,
    pub skipped: i64,
    pub clients_created: i64,
    pub projects_created: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryInput {
    pub id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tag: String,
    pub started_at: String,
    pub ended_at: String,
    #[serde(default = "default_true")]
    pub billable: bool,
    #[serde(default)]
    pub paid: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentInput {
    pub id: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    pub amount: f64,
    /// Empty means the profile's currency.
    #[serde(default)]
    pub currency: String,
    /// How many base units one unit of `currency` is worth. `None` or 0 means 1.
    #[serde(default)]
    pub rate_to_base: Option<f64>,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub note: String,
    pub paid_at: String,
    #[serde(default)]
    pub mark_entries_paid: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpenseInput {
    pub id: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub description: String,
    pub amount: f64,
    pub spent_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInput {
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub hourly_rate: f64,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
}

/// One file in the local backup history, ready for a point-in-time restore.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LocalBackup {
    pub name: String,
    /// `30/11/2026 12:00`, or empty when the name does not carry a timestamp.
    pub created_at: String,
    pub size: u64,
}

/// What a backup file contains, read without restoring it.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct BackupCheck {
    pub schema: i64,
    pub exported_at: String,
    pub profiles: i64,
    pub clients: i64,
    pub projects: i64,
    pub entries: i64,
    pub payments: i64,
    pub expenses: i64,
}

/// One row in the global search: what was found, and which screen it belongs to.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    /// `entry`, `client`, `project`, `expense` or `payment`.
    pub kind: String,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    /// The stored timestamp the row is about, for sorting and for the date shown next to it.
    pub date: String,
    /// The screen to open when the hit is chosen.
    pub view: String,
}

fn default_true() -> bool {
    true
}
