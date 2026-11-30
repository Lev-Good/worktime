import { useEffect, useRef, useState } from "react";
import { api, errorText } from "../lib/api";
import { settingBoolean, settingNumber, settingString, useApp } from "../lib/store";
import type { DriveStatus, LocalBackup, LockStatus, Settings, UpdateInfo } from "../lib/types";
import { Badge, Button, Card, Field, Input, Select, Toggle } from "../components/ui";
import { Icon } from "../components/Icon";
import { CURRENCY_OPTIONS, clampNumber, fmtDateTime } from "../lib/format";

function NumberSetting({
  label,
  hint,
  value,
  onSave,
  min = 0,
  max,
  step = 1,
}: {
  label: string;
  hint?: string;
  value: number;
  onSave: (value: number) => void;
  min?: number;
  max?: number;
  step?: number;
}) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  return (
    <Field label={label} hint={hint}>
      <Input
        type="number"
        min={min}
        max={max}
        step={step}
        value={text}
        onChange={(event) => setText(event.target.value)}
        onBlur={() => onSave(clampNumber(text, value))}
        onKeyDown={(event) => event.key === "Enter" && onSave(clampNumber(text, value))}
      />
    </Field>
  );
}

export default function SettingsView() {
  const { settings, currency, version, notify, refreshAll, reloadKey } = useApp();
  const [local, setLocal] = useState<Settings>(settings);
  const [drive, setDrive] = useState<DriveStatus | null>(null);
  const [backups, setBackups] = useState<LocalBackup[]>([]);
  const [driveBusy, setDriveBusy] = useState(false);
  const [clientId, setClientId] = useState(settingString(settings, "gdriveClientId", ""));
  const [clientSecret, setClientSecret] = useState("");
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const [repo, setRepo] = useState(settingString(settings, "updateRepo", "Lev-Good/worktime"));
  const [restoring, setRestoring] = useState(false);
  const [importing, setImporting] = useState(false);
  const [installing, setInstalling] = useState<string | null>(null);
  const [lock, setLock] = useState<LockStatus | null>(null);
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [passwordHint, setPasswordHint] = useState("");
  const [lockBusy, setLockBusy] = useState(false);
  const [diagNote, setDiagNote] = useState("");
  const [diagBusy, setDiagBusy] = useState(false);
  const restoreInput = useRef<HTMLInputElement>(null);
  const csvInput = useRef<HTMLInputElement>(null);

  useEffect(() => {
    setLocal(settings);
    setClientId(settingString(settings, "gdriveClientId", ""));
    setRepo(settingString(settings, "updateRepo", "Lev-Good/worktime"));
  }, [settings]);

  useEffect(() => {
    let alive = true;
    api
      .driveStatus()
      .then((status) => alive && setDrive(status))
      .catch(() => undefined);
    api
      .localBackups()
      .then((files) => alive && setBackups(files))
      .catch(() => undefined);
    api
      .lockStatus()
      .then((status) => {
        if (!alive) return;
        setLock(status);
        setPasswordHint(settingString(settings, "passwordHint", ""));
      })
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [reloadKey, settings]);

  const save = async (key: string, value: string) => {
    setLocal((current) => ({ ...current, [key]: value }));
    try {
      const next = await api.saveSettings({ [key]: value });
      setLocal(next);
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  const driveStatus = drive;

  const connectDrive = async () => {
    if (!clientId.trim() || !clientSecret.trim()) {
      notify("יש למלא Client ID ו-Client Secret של אפליקציית Google", "error");
      return;
    }
    setDriveBusy(true);
    try {
      const status = await api.driveConnect(clientId, clientSecret);
      setDrive(status);
      setClientSecret("");
      notify("החיבור ל-Google Drive הושלם");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setDriveBusy(false);
    }
  };

  const backupNow = async () => {
    setDriveBusy(true);
    try {
      const status = await api.driveBackup();
      setDrive(status);
      notify("הגיבוי הועלה ל-Google Drive");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setDriveBusy(false);
    }
  };

  const restore = async (id: string, name: string) => {
    if (
      !window.confirm(
        `לשחזר את הגיבוי "${name}"? כל הנתונים הנוכחיים יוחלפו בתוכן הגיבוי. מומלץ לבצע גיבוי מקומי לפני כן.`
      )
    )
      return;
    setDriveBusy(true);
    try {
      await api.driveRestore(id);
      await refreshAll();
      notify("הנתונים שוחזרו בהצלחה");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setDriveBusy(false);
    }
  };

  const loadBackups = () =>
    api
      .localBackups()
      .then(setBackups)
      .catch(() => undefined);

  const localBackup = async () => {
    try {
      const path = await api.backupLocal();
      await loadBackups();
      notify(`גיבוי מקומי נשמר: ${path}`);
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  // Reading a backup without restoring it: a backup nobody opened is a hope, not a backup.
  const verifyBackup = async (name: string) => {
    try {
      const check = await api.verifyBackup(name);
      notify(
        `הגיבוי תקין · ${check.entries} רשומות זמן, ${check.clients} לקוחות, ${check.projects} פרויקטים, ${check.payments} תשלומים, ${check.expenses} הוצאות`
      );
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  const restoreFromHistory = async (name: string) => {
    if (
      !window.confirm(
        `לשחזר את הגיבוי "${name}"? הנתונים הנוכחיים יוחלפו, וגיבוי שלהם יישמר אוטומטית.`
      )
    )
      return;
    setRestoring(true);
    try {
      const safety = await api.restoreLocalBackup(name);
      await refreshAll();
      await loadBackups();
      notify(`הגיבוי שוחזר. גיבוי המצב הקודם: ${safety}`);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setRestoring(false);
    }
  };

  const readText = (file: File) =>
    new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result ?? ""));
      reader.onerror = () => reject(reader.error ?? new Error("קריאת הקובץ נכשלה"));
      reader.readAsText(file);
    });

  // A backup that the app cannot read is not a backup: this is the local counterpart of the
  // Drive restore, and it saves the current state before replacing anything.
  const restoreLocal = async (file: File) => {
    if (
      !window.confirm(
        `לשחזר את "${file.name}"? כל הנתונים הנוכחיים יוחלפו, וגיבוי שלהם יישמר אוטומטית.`
      )
    )
      return;
    setRestoring(true);
    try {
      const safety = await api.restoreBackup(await readText(file));
      await refreshAll();
      notify(`הנתונים שוחזרו. גיבוי המצב הקודם: ${safety}`);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setRestoring(false);
    }
  };

  // A ready-made sheet for Excel: the same columns the importer understands, so a user can
  // start from a working example instead of guessing the header names.
  const downloadTemplate = () => {
    const rows = [
      "תאריך,התחלה,סיום,פרויקט,לקוח,תיאור,תגית,לחיוב,תעריף",
      "29/11/2026,09:00,11:30,אתר תדמית,חברת דוגמה,עיצוב מסך הבית,פיתוח,כן,250",
      "29/11/2026,13:00,,,חברת דוגמה,פגישת התנעה,פגישות,כן,",
    ];
    const blob = new Blob(["\uFEFF" + rows.join("\r\n")], { type: "text/csv;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = "worktime-template.csv";
    link.click();
    URL.revokeObjectURL(url);
  };

  const importCsv = async (file: File) => {
    setImporting(true);
    try {
      const summary = await api.importEntries(await readText(file));
      await refreshAll();
      notify(
        `יובאו ${summary.imported} רשומות · ${summary.skipped} דולגו · ${summary.projectsCreated} פרויקטים חדשים`
      );
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setImporting(false);
    }
  };

  const installUpdate = async (url: string, signatureUrl: string | null) => {
    setInstalling(url);
    try {
      // The backend verifies the signature before running anything; a release without one
      // comes back as an error that points the user at the release page.
      const path = await api.downloadUpdate(url, signatureUrl);
      notify(`הקובץ הורד (${path}) ואומת בחתימה, ההתקנה הופעלה`);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setInstalling(null);
    }
  };

  const checkUpdates = async () => {
    setChecking(true);
    try {
      const info = await api.checkUpdates(true);
      setUpdateInfo(info);
      notify(info.hasUpdate ? `גרסה ${info.latestVersion} זמינה להורדה` : "אתם מעודכנים בגרסה האחרונה");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setChecking(false);
    }
  };

  const savePassword = async () => {
    setLockBusy(true);
    try {
      await api.setPassword(currentPassword, newPassword, passwordHint);
      setCurrentPassword("");
      setNewPassword("");
      setLock(await api.lockStatus());
      notify("הסיסמה נשמרה — היא תידרש בכניסה הבאה");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setLockBusy(false);
    }
  };

  const removePassword = async () => {
    setLockBusy(true);
    try {
      await api.clearPassword(currentPassword);
      setCurrentPassword("");
      setNewPassword("");
      setPasswordHint("");
      setLock(await api.lockStatus());
      notify("הסיסמה הוסרה — התוכנה תיפתח בלי נעילה");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setLockBusy(false);
    }
  };

  const exportDiagnostics = async () => {
    setDiagBusy(true);
    try {
      const path = await api.exportDiagnostics(diagNote);
      notify(`קובץ האבחון נשמר: ${path}`);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setDiagBusy(false);
    }
  };

  const opacity = settingNumber(local, "floatingOpacity", 0.94);

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1 className="page-title">הגדרות</h1>
          <p className="page-sub">כל מה שקובע איך WorkTime מתנהג, נראה ומגבה את עצמו</p>
        </div>
      </div>

      <div className="grid grid-2">
        <Card title="מראה ושפה" subtitle="ערכת נושא ומטבח ברירת מחדל">
          <div className="form-grid">
            <Field label="ערכת נושא">
              <Select
                value={settingString(local, "theme", "dark")}
                options={[
                  { value: "dark", label: "כהה" },
                  { value: "light", label: "בהיר" },
                  { value: "system", label: "לפי Windows" },
                ]}
                onChange={(event) => void save("theme", event.target.value)}
              />
            </Field>
            <Field label="מטבע">
              <Select
                value={currency}
                options={CURRENCY_OPTIONS}
                onChange={(event) => void save("currency", event.target.value)}
              />
            </Field>
          </div>
        </Card>

        <Card title="עבודה ותמחור" subtitle="ברירות מחדל לחישוב שעות וחיובים">
          <div className="form-grid">
            <NumberSetting
              label="יום עבודה (שעות)"
              value={settingNumber(local, "workdayHours", 8.5)}
              step={0.5}
              onSave={(value) => void save("workdayHours", String(value))}
            />
            <NumberSetting
              label="יעד יומי (שעות)"
              value={settingNumber(local, "dailyGoalHours", 8)}
              step={0.5}
              onSave={(value) => void save("dailyGoalHours", String(value))}
            />
            <Field label="עיגול דקות" hint="הזמן שמחויב מעגל כלפי מעלה; משך העבודה נשמר כלשונו">
              <Select
                value={settingString(local, "roundingMinutes", "0")}
                options={[
                  { value: "0", label: "ללא עיגול" },
                  { value: "5", label: "5 דקות" },
                  { value: "10", label: "10 דקות" },
                  { value: "15", label: "15 דקות" },
                  { value: "30", label: "30 דקות" },
                ]}
                onChange={(event) => void save("roundingMinutes", event.target.value)}
              />
            </Field>
            <NumberSetting
              label="מינימום חיוב לרשומה (דקות)"
              hint="שיחה של 5 דקות תחויב כחצי שעה. 0 מבטל"
              value={settingNumber(local, "billingMinimumMinutes", 0)}
              min={0}
              max={240}
              onSave={(value) => void save("billingMinimumMinutes", String(value))}
            />
            <NumberSetting
              label="תוספת שעות לילה (מכפיל)"
              hint="1 = ללא תוספת. 1.5 = שעת לילה נחשבת שעה וחצי"
              value={settingNumber(local, "billingNightMultiplier", 1)}
              min={1}
              max={3}
              step={0.05}
              onSave={(value) => void save("billingNightMultiplier", String(value))}
            />
            <NumberSetting
              label="תוספת סופ״ש (מכפיל)"
              hint="חל על שעות שישי ושבת. 1 = ללא תוספת"
              value={settingNumber(local, "billingWeekendMultiplier", 1)}
              min={1}
              max={3}
              step={0.05}
              onSave={(value) => void save("billingWeekendMultiplier", String(value))}
            />
            <Field label="שעת לילה — התחלה" hint="בשעון המקומי">
              <Input
                type="time"
                value={settingString(local, "billingNightFrom", "22:00")}
                onChange={(event) =>
                  setLocal((current) => ({ ...current, billingNightFrom: event.target.value }))
                }
                onBlur={() => void save("billingNightFrom", settingString(local, "billingNightFrom", "22:00"))}
              />
            </Field>
            <Field label="שעת לילה — סוף" hint="אפשר לחצות חצות">
              <Input
                type="time"
                value={settingString(local, "billingNightTo", "06:00")}
                onChange={(event) =>
                  setLocal((current) => ({ ...current, billingNightTo: event.target.value }))
                }
                onBlur={() => void save("billingNightTo", settingString(local, "billingNightTo", "06:00"))}
              />
            </Field>
            <NumberSetting
              label="טיימרים במקביל"
              hint="כמה טיימרים אפשר להריץ בו זמנית (1–4)"
              value={settingNumber(local, "maxParallelTimers", 2)}
              min={1}
              max={4}
              onSave={(value) => void save("maxParallelTimers", String(value))}
            />
            <NumberSetting
              label="סגירה אוטומטית (שעות)"
              hint="טיימר שנשכח ייסגר אחרי מספר השעות הזה"
              value={settingNumber(local, "autoStopHours", 12)}
              min={1}
              onSave={(value) => void save("autoStopHours", String(value))}
            />
            <NumberSetting
              label="השהיה בחוסר פעילות (דקות)"
              hint="בלי תזוזת מקלדת או עכבר, הזמן מפסיק להיספר. 0 מבטל"
              value={settingNumber(local, "idlePauseMinutes", 15)}
              min={0}
              onSave={(value) => void save("idlePauseMinutes", String(value))}
            />
            <NumberSetting
              label="התראה על טיימר ארוך (שעות)"
              hint="התראה כשטיימר רץ יותר מזה בלי אישור. 0 מבטל"
              value={settingNumber(local, "longTimerHours", 5)}
              min={0}
              onSave={(value) => void save("longTimerHours", String(value))}
            />
          </div>
          <div style={{ marginTop: 8 }}>
            <Toggle
              checked={settingBoolean(local, "billableDefault", true)}
              onChange={(value) => void save("billableDefault", String(value))}
              label="רשומות חדשות מסומנות לחיוב"
              hint="ניתן לשנות לכל רשומה בנפרד"
            />
          </div>
        </Card>
      </div>

      <Card title="חשבוניות וסוגי עבודה" subtitle="הפרטים שמופיעים בדוח/חשבונית המודפסת מהמסך דוחות">
        <div className="form-grid">
          <Field label="שם העסק">
            <Input
              value={settingString(local, "businessName", "")}
              placeholder="השם שיופיע בראש המסמך"
              onChange={(event) => setLocal((current) => ({ ...current, businessName: event.target.value }))}
              onBlur={() => void save("businessName", settingString(local, "businessName", ""))}
            />
          </Field>
          <Field label="ע.מ / ח.פ">
            <Input
              value={settingString(local, "businessTaxId", "")}
              onChange={(event) => setLocal((current) => ({ ...current, businessTaxId: event.target.value }))}
              onBlur={() => void save("businessTaxId", settingString(local, "businessTaxId", ""))}
            />
          </Field>
          <Field label="כתובת">
            <Input
              value={settingString(local, "businessAddress", "")}
              onChange={(event) => setLocal((current) => ({ ...current, businessAddress: event.target.value }))}
              onBlur={() => void save("businessAddress", settingString(local, "businessAddress", ""))}
            />
          </Field>
          <Field label="טלפון">
            <Input
              value={settingString(local, "businessPhone", "")}
              onChange={(event) => setLocal((current) => ({ ...current, businessPhone: event.target.value }))}
              onBlur={() => void save("businessPhone", settingString(local, "businessPhone", ""))}
            />
          </Field>
          <NumberSetting
            label="מע״מ (%)"
            hint="0 מציג חשבונית בלי מע״מ"
            value={settingNumber(local, "vatRate", 0)}
            min={0}
            max={100}
            onSave={(value) => void save("vatRate", String(value))}
          />
          <Field label="סוגי עבודה" hint="מופרדים בפסיק; מוצעים בטופס הרשומה ובסינון">
            <Input
              value={settingString(local, "workTypes", "")}
              placeholder="פיתוח,פגישות,אדמין"
              onChange={(event) => setLocal((current) => ({ ...current, workTypes: event.target.value }))}
              onBlur={() => void save("workTypes", settingString(local, "workTypes", ""))}
            />
          </Field>
          <Field label="הערה בתחתית החשבונית" className="span-2">
            <Input
              value={settingString(local, "invoiceNote", "")}
              placeholder="למשל: התשלום בתוך 30 יום, פרטי חשבון להעברה"
              onChange={(event) => setLocal((current) => ({ ...current, invoiceNote: event.target.value }))}
              onBlur={() => void save("invoiceNote", settingString(local, "invoiceNote", ""))}
            />
          </Field>
        </div>
      </Card>

      <div className="grid grid-2">
        <Card title="שעון צף" subtitle="חלון מינימליסטי שקוף שתמיד על המסך">
          <Toggle
            checked={settingBoolean(local, "floatingEnabled", false)}
            onChange={async (value) => {
              try {
                await api.setFloating(value);
                setLocal((current) => ({ ...current, floatingEnabled: String(value) }));
              } catch (error) {
                notify(errorText(error), "error");
              }
            }}
            label="הצגת השעון הצף"
            hint="אפשר לגרור אותו לכל מקום על המסך"
          />
          <Toggle
            checked={settingBoolean(local, "floatingSeconds", true)}
            onChange={(value) => void save("floatingSeconds", String(value))}
            label="הצגת שניות"
          />
          <Toggle
            checked={settingBoolean(local, "floatingCompact", false)}
            onChange={(value) => void save("floatingCompact", String(value))}
            label="מצב קומפקטי"
            hint="רק השעון, בלי שם הפרויקט"
          />
          <Toggle
            checked={settingBoolean(local, "floatingAlwaysOnTop", true)}
            onChange={(value) => void save("floatingAlwaysOnTop", String(value))}
            label="תמיד מעל חלונות אחרים"
          />
          <Field label={`אטימות השעון — ${Math.round(opacity * 100)}%`}>
            <input
              type="range"
              min={0.6}
              max={1}
              step={0.02}
              value={opacity}
              onChange={(event) =>
                setLocal((current) => ({ ...current, floatingOpacity: event.target.value }))
              }
              onPointerUp={(event) => void save("floatingOpacity", event.currentTarget.value)}
            />
          </Field>
        </Card>

        <Card title="שורת המשימות והפעלה" subtitle="שליטה מלאה בלי לפתוח את החלון">
          <Toggle
            checked={settingBoolean(local, "trayShowTimer", true)}
            onChange={(value) => void save("trayShowTimer", String(value))}
            label="הצגת הטיימר בתפריט שורת המשימות"
            hint="הזמן והפרויקט הפעיל מופיעים בראש התפריט"
          />
          <Toggle
            checked={settingBoolean(local, "globalHotkeyEnabled", true)}
            onChange={(value) => void save("globalHotkeyEnabled", String(value))}
            label="קיצור מקלדת גלובלי: Ctrl+Alt+Space"
            hint="מתחיל או עוצר את הטיימר מכל תוכנה. אם צירוף אחר תופס אותו, הוא לא יירשם"
          />
          <Toggle
            checked={settingBoolean(local, "autostart", false)}
            onChange={(value) => void save("autostart", String(value))}
            label="הפעלה אוטומטית עם Windows"
            hint="התוכנה תעלה minimized לשורת המשימות"
          />
          <Toggle
            checked={settingBoolean(local, "notificationsEnabled", true)}
            onChange={(value) => void save("notificationsEnabled", String(value))}
            label="התראות מערכת"
          />
          <div className="note">
            <Icon name="info" size={16} />
            <span>
              סגירת החלון משאירה את התוכנה פועלת ברקע. ליציאה מלאה אפשר להשתמש ב־״יציאה״ בתפריט
              שורת המשימות.
            </span>
          </div>
        </Card>
      </div>

      <Card title="נעילת התוכנה" subtitle="סיסמה שנדרשת בפתיחה — להגנה על הנתונים במחשב משותף">
        <div className="form-grid">
          <Field label={lock?.enabled ? "סיסמה נוכחית" : "סיסמה נוכחית (אם קיימת)"}>
            <Input
              type="password"
              value={currentPassword}
              onChange={(event) => setCurrentPassword(event.target.value)}
              placeholder="••••••••"
            />
          </Field>
          <Field label="סיסמה חדשה" hint="לפחות 4 תווים">
            <Input
              type="password"
              value={newPassword}
              onChange={(event) => setNewPassword(event.target.value)}
              placeholder="••••••••"
            />
          </Field>
          <Field label="רמז לסיסמה" hint="יוצג רק למי שלוחץ ׳שכחתי את הסיסמה׳">
            <Input
              value={passwordHint}
              onChange={(event) => setPasswordHint(event.target.value)}
              placeholder="לדוגמה: שם הכלב + שנה"
            />
          </Field>
        </div>
        <div className="row" style={{ marginTop: 10 }}>
          <Button
            variant="primary"
            loading={lockBusy}
            disabled={!newPassword}
            onClick={() => void savePassword()}
          >
            {lock?.enabled ? "החלפת סיסמה" : "הפעלת נעילה"}
          </Button>
          {lock?.enabled && (
            <Button variant="ghost" loading={lockBusy} onClick={() => void removePassword()}>
              הסרת הסיסמה
            </Button>
          )}
          <span className="muted small">
            רק גיבוב (hash) של הסיסמה נשמר במסד — לא הסיסמה עצמה.
          </span>
        </div>
      </Card>

      <div id="backup-card">
      <Card
        title="גיבוי ושחזור"
        subtitle="גיבוי מקומי או לחשבון Google Drive — קובץ JSON אחד עם כל הנתונים"
        actions={<Badge tone={driveStatus?.connected ? "ok" : "neutral"}>{driveStatus?.connected ? "מחובר" : "לא מחובר"}</Badge>}
      >
        <div className="stack" style={{ gap: 16 }}>
          <div className="row" style={{ flexWrap: "wrap", gap: 8 }}>
            <Button variant="soft" icon="download" onClick={() => void localBackup()}>
              גיבוי מקומי עכשיו
            </Button>
            <Button
              variant="ghost"
              icon="refresh"
              loading={restoring}
              onClick={() => restoreInput.current?.click()}
            >
              שחזור מקובץ גיבוי
            </Button>
            <Button
              variant="ghost"
              icon="cloud"
              loading={importing}
              onClick={() => csvInput.current?.click()}
            >
              ייבוא שעות מ-CSV
            </Button>
            <Button variant="ghost" icon="download" onClick={downloadTemplate}>
              הורדת תבנית לייבוא
            </Button>
            <input
              ref={restoreInput}
              type="file"
              accept=".json,application/json"
              style={{ display: "none" }}
              onChange={(event) => {
                const file = event.target.files?.[0];
                event.target.value = "";
                if (file) void restoreLocal(file);
              }}
            />
            <input
              ref={csvInput}
              type="file"
              accept=".csv,text/csv"
              style={{ display: "none" }}
              onChange={(event) => {
                const file = event.target.files?.[0];
                event.target.value = "";
                if (file) void importCsv(file);
              }}
            />
            <span className="muted small">
              שחזור מחליף את כל הנתונים (ונשמר גיבוי של המצב הנוכחי). ייבוא CSV מוסיף שעות ומדלג על
              חופפות.
            </span>
          </div>

          <div className="stack" style={{ gap: 8 }}>
            <div className="row" style={{ justifyContent: "space-between", alignItems: "center" }}>
              <span className="section-title">היסטוריית גיבויים מקומיים ({backups.length})</span>
              <Button size="sm" variant="ghost" icon="refresh" onClick={() => void loadBackups()}>
                רענון
              </Button>
            </div>
            {backups.length === 0 ? (
              <p className="muted small">
                עוד אין גיבויים מקומיים. כל גיבוי נשמר בתיקיית WorkTime עם תאריך בשם, וכאן אפשר
                לחזור לנקודה מסוימת בזמן.
              </p>
            ) : (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>מתי</th>
                      <th>קובץ</th>
                      <th className="num">גודל</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {backups.map((backup) => (
                      <tr key={backup.name}>
                        <td className="nowrap">{backup.createdAt || "—"}</td>
                        <td className="mono small">{backup.name}</td>
                        <td className="num">{Math.max(1, Math.round(backup.size / 1024))} KB</td>
                        <td>
                          <div className="row-actions">
                            <Button
                              size="sm"
                              variant="ghost"
                              onClick={() => void verifyBackup(backup.name)}
                            >
                              בדיקה
                            </Button>
                            <Button
                              size="sm"
                              variant="soft"
                              icon="refresh"
                              loading={restoring}
                              onClick={() => void restoreFromHistory(backup.name)}
                            >
                              שחזור
                            </Button>
                          </div>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            <span className="muted small">
              נשמרות {settingNumber(local, "backupKeep", 10)} הגרסאות האחרונות; לפני כל שחזור
              נשמר גם גיבוי "before-restore" של המצב שהיה, כדי שאפשר יהיה לחזור ממנו.
            </span>
          </div>

          <div className="divider" />

          <div className="row" style={{ alignItems: "flex-start", gap: 16 }}>
            <div className="stack" style={{ flex: 2, minWidth: 280 }}>
              <div className="section-title">Google Drive</div>
              <p className="muted small">
                כדי לחבר את Drive צריך ליצור אפליקציית OAuth מסוג Desktop ב-Google Cloud Console,
                ולהדביק כאן את ה-Client ID וה-Client Secret. ההרשאה היחידה המבוקשת היא{" "}
                <span className="mono">drive.file</span> — גישה רק לקבצים שהתוכנה יצרה.
              </p>
              <div className="form-grid">
                <Field label="Client ID">
                  <Input
                    value={clientId}
                    onChange={(event) => setClientId(event.target.value)}
                    placeholder="xxxx.apps.googleusercontent.com"
                  />
                </Field>
                <Field label="Client Secret" hint="נשמר מקומית במחשב בלבד">
                  <Input
                    type="password"
                    value={clientSecret}
                    onChange={(event) => setClientSecret(event.target.value)}
                    placeholder="••••••••"
                  />
                </Field>
              </div>
              <div className="row">
                <Button
                  variant="primary"
                  icon="drive"
                  loading={driveBusy}
                  onClick={() => void connectDrive()}
                >
                  {driveStatus?.connected ? "חיבור מחדש" : "התחברות ל-Google Drive"}
                </Button>
                {driveStatus?.connected && (
                  <>
                    <Button variant="soft" icon="cloud" loading={driveBusy} onClick={() => void backupNow()}>
                      גיבוי עכשיו
                    </Button>
                    <Button
                      variant="ghost"
                      onClick={async () => {
                        try {
                          await api.driveDisconnect();
                          setDrive(await api.driveStatus());
                          notify("החיבור ל-Drive נותק");
                        } catch (error) {
                          notify(errorText(error), "error");
                        }
                      }}
                    >
                      ניתוק
                    </Button>
                  </>
                )}
              </div>
              {driveStatus?.connected && (
                <span className="muted small">
                  {driveStatus.account || "מחובר"} · גיבוי אחרון:{" "}
                  {driveStatus.lastBackupAt ? fmtDateTime(driveStatus.lastBackupAt) : "טרם בוצע"}
                </span>
              )}
            </div>

            <div className="stack" style={{ flex: 1, minWidth: 220 }}>
              <Toggle
                checked={settingBoolean(local, "backupEnabled", false)}
                onChange={(value) => void save("backupEnabled", String(value))}
                label="גיבוי אוטומטי"
                hint="רץ ברקע כל עוד התוכנה פתוחה"
              />
              <NumberSetting
                label="תדירות (שעות)"
                value={settingNumber(local, "backupIntervalHours", 24)}
                min={1}
                onSave={(value) => void save("backupIntervalHours", String(value))}
              />
              <NumberSetting
                label="גרסאות לשמירה"
                hint="כמה גיבויים אוטומטיים לשמור לפני מחיקת הישן"
                value={settingNumber(local, "backupKeep", 10)}
                min={1}
                max={100}
                onSave={(value) => void save("backupKeep", String(value))}
              />
            </div>
          </div>

          {driveStatus?.connected && (
            <div className="stack">
              <div className="section-title">גיבויים בדרייב ({driveStatus.files.length})</div>
              {driveStatus.files.length === 0 ? (
                <p className="muted small">עוד אין גיבויים בתיקיית WorkTime Backups.</p>
              ) : (
                <div className="table-wrap">
                  <table className="table">
                    <thead>
                      <tr>
                        <th>שם הקובץ</th>
                        <th>תאריך</th>
                        <th className="num">גודל</th>
                        <th />
                      </tr>
                    </thead>
                    <tbody>
                      {driveStatus.files.map((file) => (
                        <tr key={file.id}>
                          <td className="mono small">{file.name}</td>
                          <td>{fmtDateTime(file.createdAt)}</td>
                          <td className="num">{Math.max(1, Math.round(file.size / 1024))} KB</td>
                          <td>
                            <div className="row-actions">
                              <Button
                                size="sm"
                                variant="ghost"
                                icon="refresh"
                                onClick={() => void restore(file.id, file.name)}
                              >
                                שחזור
                              </Button>
                            </div>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}
            </div>
          )}
        </div>
      </Card>
      </div>

      <Card
        title="ייבוא מאקסל"
        subtitle="מהנתונים של התוכנה הקודמת או מקובץ שעבדתם עליו — בלי להקליד שוב"
        actions={
          <Button size="sm" variant="soft" icon="download" onClick={downloadTemplate}>
            תבנית לדוגמה
          </Button>
        }
      >
        <div className="grid grid-2" style={{ gap: 20 }}>
          <div className="stack" style={{ gap: 10 }}>
            <span className="section-title">איך מכינים את האקסל</span>
            <ol className="muted small" style={{ margin: 0, paddingInlineStart: 20, lineHeight: 1.9 }}>
              <li>שורה ראשונה = שמות העמודות. הסדר לא חשוב, והשמות בעברית או באנגלית.</li>
              <li>
                עמודות נתמכות: <span className="mono">תאריך</span> (חובה),{" "}
                <span className="mono">התחלה</span>, <span className="mono">סיום</span>,{" "}
                <span className="mono">משך</span>, <span className="mono">פרויקט</span>,{" "}
                <span className="mono">לקוח</span>, <span className="mono">תיאור</span>,{" "}
                <span className="mono">תגית</span>, <span className="mono">לחיוב</span>,{" "}
                <span className="mono">תעריף</span>.
              </li>
              <li>
                תאריך בפורמט <span className="mono">29/11/2026</span> (גם{" "}
                <span className="mono">2026-11-29</span> עובד), ואפשר לכתוב תאריך ושעה בתא אחד:{" "}
                <span className="mono">29/11/2026 09:00</span>.
              </li>
              <li>
                במקום שעת סיום אפשר לתת משך: <span className="mono">1:30</span> או שעות עשרוניות{" "}
                <span className="mono">1.5</span>.
              </li>
              <li>
                ב-Excel: קובץ ← שמירה בשם ← סוג <span className="mono">CSV UTF-8</span>. אפשר גם
                לייצא מאקסל עם נקודה-פסיק כמפריד — התוכנה מזהה לבד.
              </li>
              <li>בחזרה לכאן: גיבוי ושחזור ← ייבוא שעות מ-CSV.</li>
            </ol>
          </div>

          <div className="stack" style={{ gap: 10 }}>
            <span className="section-title">מה קורה לייבוא</span>
            <ul className="muted small" style={{ margin: 0, paddingInlineStart: 20, lineHeight: 1.9 }}>
              <li>כל שורה הופכת לרשומת זמן בפרופיל הפעיל; שעה בלי סיום נחשבת רשומה פתוחה.</li>
              <li>לקוחות ופרויקטים שנמצאים בקובץ אך לא בתוכנה נוצרים אוטומטית ומקושרים.</li>
              <li>
                עמודת <span className="mono">תעריף</span> קובעת את מחיר הרשומה; בלי עמודה כזו
                משתמשים בתעריף של הפרויקט, הלקוח או הפרופיל.
              </li>
              <li>שורות שחופפות לרשומות קיימות מדולגות, כך שאותו קובץ אפשר לייבא פעמיים בלי כפילות.</li>
              <li>ההודעה בסיום מפרטת כמה יובאו, כמה דולגו וכמה לקוחות ופרויקטים נוצרו.</li>
            </ul>
            <div className="note">
              <Icon name="info" size={16} />
              <span>
                הייצוא הקיים (דוחות ← ייצוא CSV) משתמש באותן עמודות, ולכן קובץ שיוצא מהתוכנה
                יכול לחזור אליה.
              </span>
            </div>
          </div>
        </div>
      </Card>

      <Card
        title="עדכוני גרסה"
        subtitle="בדיקה מול דף המהדורה ב-GitHub, כולל פירוט מה חדש"
        actions={<Badge tone="accent">גרסה {version}</Badge>}
      >
        <div className="grid grid-2" style={{ gap: 16 }}>
          <div className="stack">
            <Field label="מאגר העדכונים" hint="בפורמט owner/repo">
              <Input
                value={repo}
                onChange={(event) => setRepo(event.target.value)}
                onBlur={() => void save("updateRepo", repo.trim())}
              />
            </Field>
            <Toggle
              checked={settingBoolean(local, "autoCheckUpdates", true)}
              onChange={(value) => void save("autoCheckUpdates", String(value))}
              label="בדיקת עדכונים אוטומטית"
              hint="פעם ב-12 שעות, ובשקט ברקע"
            />
            <div className="row">
              <Button variant="primary" icon="cloud" loading={checking} onClick={() => void checkUpdates()}>
                בדיקת עדכון
              </Button>
              {updateInfo && (
                <Button variant="ghost" onClick={() => void api.openUrl(updateInfo.pageUrl)}>
                  דף המהדורה
                </Button>
              )}
            </div>
            <span className="muted small">
              הבדיקה משתמשת ב-GitHub Releases API ומציגה את הערות הגרסה ואת קובצי ההתקנה.
            </span>
          </div>

          <div className="stack">
            {updateInfo ? (
              <>
                <div className="row">
                  <strong>{updateInfo.title}</strong>
                  {updateInfo.hasUpdate ? (
                    <Badge tone="ok">גרסה {updateInfo.latestVersion} זמינה</Badge>
                  ) : (
                    <Badge tone="neutral">מעודכן</Badge>
                  )}
                </div>
                {updateInfo.publishedAt && (
                  <span className="muted small">
                    פורסם: {fmtDateTime(updateInfo.publishedAt)}
                  </span>
                )}
                <div className="release-notes">
                  {updateInfo.notes || "לא צורפו הערות גרסה למהדורה הזו."}
                </div>
                {updateInfo.assets.length > 0 && (
                  <div className="stack" style={{ gap: 6 }}>
                    <span className="section-title">קובצי התקנה</span>
                    {updateInfo.assets.map((asset) => (
                      <div className="row" key={asset.url}>
                        <Button
                          size="sm"
                          variant="soft"
                          icon="download"
                          onClick={() => void api.openUrl(asset.url)}
                        >
                          הורדה
                        </Button>
                        {/\.(exe|msi)$/i.test(asset.name) && (
                          <Button
                            size="sm"
                            variant="primary"
                            icon="download"
                            loading={installing === asset.url}
                            disabled={!asset.signatureUrl}
                            title={
                              asset.signatureUrl
                                ? "הקובץ יאומת בחתימה לפני הרצה"
                                : "המהדורה לא פורסמה עם חתימה — הורידו ידנית מדף המהדורה"
                            }
                            onClick={() => void installUpdate(asset.url, asset.signatureUrl)}
                          >
                            {asset.signatureUrl ? "הורד והתקן" : "ללא חתימה"}
                          </Button>
                        )}
                        <span className="small mono">{asset.name}</span>
                        <span className="muted small">
                          {Math.max(1, Math.round(asset.size / 1024 / 1024))} MB
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </>
            ) : (
              <div className="note">
                <Icon name="info" size={16} />
                <span>
                  לחצו על בדיקת עדכון כדי לראות את הגרסה האחרונה שפורסמה, מה נוסף בה, וקישור
                  להורדה.
                </span>
              </div>
            )}
          </div>
        </div>
      </Card>

      <Card
        title="לוגים ואבחון"
        subtitle="כשמשהו נשבר, קובץ אחד עם כל מה שצריך כדי להבין למה"
      >
        <div className="stack" style={{ gap: 12 }}>
          <p className="muted small">
            התוכנה כותבת לוג מקומי מתגלגל (שבעה קבצים אחרונים). שום דבר לא נשלח לשום מקום —
            ״ייצוא אבחון״ אוסף גרסה, מונה רשומות וסוף הלוג לקובץ אחד, ואתם מחליטים למי לשלוח
            אותו.
          </p>
          <Field label="מה קרה? (יתווסף לקובץ האבחון)">
            <Input
              value={diagNote}
              onChange={(event) => setDiagNote(event.target.value)}
              placeholder="לדוגמה: התוכנה נסגרה כשהפעלתי טיימר מפרויקט עם תגית"
            />
          </Field>
          <div className="row">
            <Button variant="soft" icon="download" loading={diagBusy} onClick={() => void exportDiagnostics()}>
              ייצוא קובץ אבחון
            </Button>
            <Button
              variant="ghost"
              icon="folder"
              onClick={async () => {
                try {
                  await api.openLogs();
                } catch (error) {
                  notify(errorText(error), "error");
                }
              }}
            >
              פתיחת תיקיית הלוגים
            </Button>
          </div>
        </div>
      </Card>

      <Card title="אודות">
        <div className="row" style={{ justifyContent: "space-between", alignItems: "flex-start" }}>
          <div className="stack" style={{ gap: 6 }}>
            <strong>WorkTime {version}</strong>
            <span className="muted small">
              ניהול זמן עבודה קומפקטי ל-Windows · Tauri + Rust + SQLite · קובץ התקנה קטן וצריכת
              זיכרון נמוכה.
            </span>
            <span className="muted small">
              הנתונים נשמרים מקומית במחשב. גיבוי ל-Google Drive מתבצע רק ביוזמתכם.
            </span>
          </div>
        </div>
      </Card>
    </div>
  );
}
