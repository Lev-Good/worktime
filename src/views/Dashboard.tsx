import { useEffect, useMemo, useState } from "react";
import { api, errorText } from "../lib/api";
import { settingNumber, useApp } from "../lib/store";
import type {
  BackupHealth,
  BudgetForecastRow,
  Dashboard as DashboardData,
  Entry,
} from "../lib/types";
import { Badge, BarChart, Button, Card, Empty, ProgressRing, Stat } from "../components/ui";
import { Icon } from "../components/Icon";
import { fmtClock, fmtHM, fmtMoney, fmtTime, relativeDay, todayISO } from "../lib/format";
import { hebrewDay } from "../lib/hebrew";

export default function Dashboard() {
  const { settings, currency, timer, timers, projects, navigate, notify, reloadKey } = useApp();
  const [data, setData] = useState<DashboardData | null>(null);
  const [recent, setRecent] = useState<Entry[]>([]);
  const [forecast, setForecast] = useState<BudgetForecastRow[]>([]);
  const [backup, setBackup] = useState<BackupHealth | null>(null);
  const [projectId, setProjectId] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    Promise.all([
      api.dashboard(),
      api.entries({ limit: 6 }).then((page) => page.entries),
      api.budgetForecast(),
      api.backupHealth(),
    ])
      .then(([dashboardData, entries, budgetRows, health]) => {
        if (!alive) return;
        setData(dashboardData);
        setRecent(entries);
        setForecast(budgetRows);
        setBackup(health);
      })
      .catch((error) => notify(errorText(error), "error"));
    return () => {
      alive = false;
    };
  }, [reloadKey, notify]);

  useEffect(() => {
    if (timer.active) {
      setProjectId(timer.active.projectId ?? "");
      setDescription(timer.active.description);
    }
  }, [timer.active?.id]);

  const goalHours = settingNumber(settings, "dailyGoalHours", 8);
  const workday = settingNumber(settings, "workdayHours", 8.5);
  const goalSeconds = goalHours * 3600;
  const todaySeconds = data?.todaySeconds ?? 0;
  // The backend prices the running entry the way stopping will (rounding included), so
  // show its amount instead of recomputing the raw elapsed time here.
  const liveEarnings = timer.active?.amount ?? 0;

  // The Hebrew date and holiday belong next to the week, so a day off is visible before a
  // timer is started on it.
  const hebrewToday = useMemo(() => hebrewDay(todayISO()), []);

  const weekData = useMemo(
    () => (data?.weekDays ?? []).map((day) => ({ label: day.label, seconds: day.seconds })),
    [data]
  );

  const maxParallel = Math.max(1, settingNumber(settings, "maxParallelTimers", 2));
  const canAddParallel = timers.length < maxParallel;

  const start = async (parallel = false) => {
    setBusy(true);
    try {
      await api.startTimer(projectId || null, description, parallel);
      setDescription("");
      notify(parallel ? "טיימר נוסף הופעל במקביל" : "הטיימר הופעל. עבודה נעימה!");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  };

  const stop = async (id?: string) => {
    setBusy(true);
    try {
      await api.stopTimer(id ?? null);
      notify("הרשומה נשמרה ביומן העבודה");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  };

  const startQuick = async (id: string) => {
    try {
      await api.startTimer(id);
      notify("הטיימר הופעל");
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  const togglePause = async (id?: string, paused = timer.paused) => {
    setBusy(true);
    try {
      if (paused) {
        await api.resumeTimer(id ?? null);
        notify("חזרתם לעבודה — הטיימר ממשיך מאותה נקודה");
      } else {
        await api.pauseTimer(id ?? null);
        notify("הטיימר הושהה; זמן ההפסקה לא ייחשב לחיוב");
      }
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  };

  const continueLast = async () => {
    setBusy(true);
    try {
      await api.continueLast();
      notify("המשך מהרשומה האחרונה");
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="page">
      {/* Deliberately quiet: a reminder, not a warning. The button lands on the backup card. */}
      {backup && !backup.enabled && (
        <div className="note">
          <Icon name="cloud" size={16} />
          <span>
            גיבוי אוטומטי לא הופעל. הנתונים שמורים במחשב הזה — כדאי להפעיל גיבוי כדי שגם מחיקה
            או תקלה לא ימחקו אותם.
          </span>
          <Button
            size="sm"
            variant="soft"
            onClick={() => {
              navigate("settings");
              window.setTimeout(
                () => document.getElementById("backup-card")?.scrollIntoView({ behavior: "smooth", block: "center" }),
                160
              );
            }}
          >
            להפעלת הגיבוי
          </Button>
        </div>
      )}

      <div className="grid grid-4">
        <Stat
          label="שעות היום"
          value={fmtHM(todaySeconds)}
          sub={`יעד יומי ${goalHours} שעות`}
          tone="accent"
        />
        <Stat
          label="שעות השבוע"
          value={fmtHM(data?.weekSeconds ?? 0)}
          sub={`${data?.entriesToday ?? 0} רשומות היום`}
        />
        <Stat
          label="הכנסות היום"
          value={fmtMoney(data?.todayEarnings ?? 0, currency)}
          sub={`שבועי ${fmtMoney(data?.weekEarnings ?? 0, currency)}`}
          tone="ok"
        />
        <Stat
          label="ממתין לתשלום"
          value={fmtMoney(data?.unpaidTotal ?? 0, currency)}
          sub={`${data?.activeClients ?? 0} לקוחות פעילים`}
          tone={data && data.unpaidTotal > 0 ? "warn" : undefined}
        />
      </div>

      <div className="grid grid-timer">
        <Card
          className="card-hero"
          title="הטיימר שלי"
          subtitle={
            timers.length > 1
              ? `${timers.length} טיימרים רצים במקביל — כל אחד נמדד בנפרד`
              : timer.paused
                ? "הטיימר מושהה — הזמן הזה אינו נספר"
                : timer.running
                  ? "העבודה נמדדת בזמן אמת"
                  : "בחרו פרויקט והתחילו לעבוד"
          }
          actions={
            <Badge tone={timer.paused ? "warn" : timer.running ? "ok" : "neutral"}>
              {timer.paused ? "מושהה" : timer.running ? "פעיל" : "ממוכן"}
            </Badge>
          }
        >
          <div className="timer-display">
            <div className={`timer-clock ${timer.running ? "is-running" : ""}`}>
              {fmtClock(timer.elapsedSec)}
            </div>
            <div className="timer-meta">
              <strong>{timer.running ? timer.projectName ?? "ללא פרויקט" : "לא פעיל"}</strong>
              <span>
                {timer.running
                  ? `${timer.clientName ?? "ללא לקוח"} · ${fmtMoney(timer.rate, currency)} לשעה`
                  : "ברגע שמתחילים, הכול נרשם אוטומטית לפרויקט וללקוח"}
              </span>
              {timer.running && (
                <span className="mono small">שווי נוכחי: {fmtMoney(liveEarnings, currency)}</span>
              )}
            </div>
            <div className="spacer" />
            <Button
              variant={timer.running ? "danger" : "primary"}
              size="lg"
              icon={timer.running ? "stop" : "play"}
              loading={busy}
              onClick={() => void (timer.running ? stop(timer.active?.id) : start())}
            >
              {timer.running ? "עצור וסכם" : "התחל עבודה"}
            </Button>
            {timer.running && (
              <Button
                variant="soft"
                size="lg"
                icon="clock"
                loading={busy}
                onClick={() => void togglePause()}
              >
                {timer.paused ? "המשך" : "הפסקה"}
              </Button>
            )}
            {timer.running && (
              <Button
                variant="outline"
                size="lg"
                icon="plus"
                loading={busy}
                disabled={!canAddParallel}
                title={
                  canAddParallel
                    ? "פתיחת טיימר נוסף במקביל לזה שרץ"
                    : `רצים כבר ${maxParallel} טיימרים — אפשר להעלות את המגבלה בהגדרות`
                }
                onClick={() => void start(true)}
              >
                במקביל
              </Button>
            )}
          </div>

          {timers.length > 1 && (
            <div className="stack" style={{ marginTop: 14, gap: 8 }}>
              <span className="section-title">כל הטיימרים הפעילים</span>
              {timers.map((entry) => (
                <div
                  key={entry.id}
                  className="row"
                  style={{ justifyContent: "space-between", alignItems: "center" }}
                >
                  <div className="list-main">
                    <strong>
                      {entry.projectName ?? "ללא פרויקט"}
                      {entry.description ? ` · ${entry.description}` : ""}
                    </strong>
                    <span className="muted small">
                      {entry.pausedAt ? "מושהה" : "רץ"} · {fmtHM(entry.durationSec)} ·{" "}
                      {fmtMoney(entry.amount, currency)}
                    </span>
                  </div>
                  <div className="row">
                    <Button
                      size="sm"
                      variant="soft"
                      onClick={() => void togglePause(entry.id, entry.pausedAt !== null)}
                    >
                      {entry.pausedAt ? "המשך" : "הפסקה"}
                    </Button>
                    <Button size="sm" variant="danger" onClick={() => void stop(entry.id)}>
                      עצור
                    </Button>
                  </div>
                </div>
              ))}
            </div>
          )}

          <div className="timer-controls">
              <label className="field">
                <span className="field-label">
                  {timer.running ? "המשימה הבאה / במקביל" : "פרויקט"}
                </span>
                <select
                  className="input select"
                  value={projectId}
                  onChange={(event) => setProjectId(event.target.value)}
                >
                  <option value="">ללא פרויקט</option>
                  {projects
                    .filter((project) => !project.archived)
                    .map((project) => (
                      <option key={project.id} value={project.id}>
                        {project.name}
                        {project.clientName ? ` · ${project.clientName}` : ""}
                      </option>
                    ))}
                </select>
              </label>
              <label className="field">
                <span className="field-label">
                  {timer.running ? "מה עושים במשימה הבאה?" : "מה עושים עכשיו?"}
                </span>
                <input
                  className="input"
                  placeholder="לדוגמה: עיצוב מסך הבית"
                  value={description}
                  maxLength={180}
                  onChange={(event) => setDescription(event.target.value)}
                  onKeyDown={(event) => event.key === "Enter" && void start()}
                />
              </label>
            </div>

          {!timer.running && (
            <div className="row" style={{ marginTop: 10 }}>
              <Button variant="ghost" size="sm" icon="clock" loading={busy} onClick={() => void continueLast()}>
                המשך את הרשומה האחרונה
              </Button>
            </div>
          )}

          {projects.length > 0 ? (
            <div className="quick-projects">
              {projects
                .filter((project) => !project.archived)
                .slice(0, 6)
                .map((project) => (
                  <button
                    key={project.id}
                    type="button"
                    className={`chip ${timer.active?.projectId === project.id ? "is-active" : ""}`}
                    onClick={() => void startQuick(project.id)}
                    title={
                      timer.running
                        ? `החלפה מהירה: עצירת הטיימר הנוכחי ומעבר ל${project.name}`
                        : `התחלת טיימר ב${project.name}`
                    }
                  >
                    <span className="chip-dot" style={{ background: project.color }} />
                    {project.name}
                  </button>
                ))}
            </div>
          ) : (
            <div className="note" style={{ marginTop: 16 }}>
              <Icon name="info" size={16} />
              <span>
                עוד לא הוגדרו פרויקטים. אפשר להתחיל טיימר כללי, או להוסיף פרויקט ראשון כדי לשייך את
                השעות ללקוח.
              </span>
              <Button size="sm" variant="soft" onClick={() => navigate("projects")}>
                הוספת פרויקט
              </Button>
            </div>
          )}
        </Card>

        <Card title="היעד היומי" subtitle={`${workday} שעות ביום עבודה`}>
          <div className="row" style={{ justifyContent: "space-between", alignItems: "center" }}>
            <ProgressRing
              progress={goalSeconds > 0 ? todaySeconds / goalSeconds : 0}
              label={fmtHM(todaySeconds)}
              sub={goalSeconds > 0 ? `${Math.round((todaySeconds / goalSeconds) * 100)}% מהיעד` : "ללא יעד"}
            />
            <div className="stack" style={{ flex: 1 }}>
              <div className="kv">
                <dt>הכנסה היום</dt>
                <dd>{fmtMoney(data?.todayEarnings ?? 0, currency)}</dd>
                <dt>החודש</dt>
                <dd>{fmtHM(data?.monthSeconds ?? 0)}</dd>
                <dt>שולם עד היום</dt>
                <dd>{fmtMoney(data?.paidTotal ?? 0, currency)}</dd>
              </div>
              <div className="progress-bar">
                <span
                  style={{
                    width: `${Math.min(100, goalSeconds > 0 ? (todaySeconds / goalSeconds) * 100 : 0)}%`,
                  }}
                />
              </div>
              <span className="muted small">
                {goalSeconds > 0 && todaySeconds >= goalSeconds
                  ? "הגעתם ליעד היומי — כל הכבוד!"
                  : `נותרו ${fmtHM(Math.max(0, goalSeconds - todaySeconds))} עד ליעד`}
              </span>
            </div>
          </div>
        </Card>
      </div>

      <div className="grid grid-2">
        <Card
          title="רווח החודש"
          subtitle="מה שנכנס פחות מה שיצא"
          actions={
            <Badge tone={(data?.monthProfit ?? 0) >= 0 ? "ok" : "warn"}>
              {fmtMoney(data?.monthProfit ?? 0, currency)}
            </Badge>
          }
        >
          <div className="kv">
            <dt>הכנסות החודש</dt>
            <dd>{fmtMoney(data?.monthEarnings ?? 0, currency)}</dd>
            <dt>הוצאות החודש</dt>
            <dd>{fmtMoney(data?.monthExpenses ?? 0, currency)}</dd>
            <dt>רווח</dt>
            <dd className={(data?.monthProfit ?? 0) >= 0 ? "" : "is-negative"}>
              {fmtMoney(data?.monthProfit ?? 0, currency)}
            </dd>
          </div>
          {Math.abs(data?.monthProfit ?? 0) >= 0 && (
            <Button size="sm" variant="ghost" onClick={() => navigate("expenses")}>
              לניהול ההוצאות
            </Button>
          )}
        </Card>

        <Card title="תחזית תקציב" subtitle="לפי הקצב של החודש, לא לפי מה שכבר נשרף">
          {forecast.length === 0 ? (
            <Empty
              title="אין פרויקטים עם תקציב"
              hint="הגדירו תקציב לפרויקט כדי לקבל התראה לפני שהכסף נגמר, ולא אחרי."
            />
          ) : (
            <div className="stack" style={{ gap: 12 }}>
              {forecast.map((row) => (
                <div key={row.projectId} className="row" style={{ justifyContent: "space-between" }}>
                  <div className="list-main">
                    <strong>{row.name}</strong>
                    <span>
                      {fmtMoney(row.spent, currency)} מתוך {fmtMoney(row.budget, currency)}
                    </span>
                  </div>
                  <Badge
                    tone={row.state === "over" ? "warn" : row.state === "watch" ? "accent" : "ok"}
                  >
                    {row.state === "over"
                      ? "חריגה"
                      : row.state === "watch"
                        ? `נותרו ${row.daysUntilOver ?? 0} ימים`
                        : "בקצב תקין"}
                  </Badge>
                </div>
              ))}
            </div>
          )}
        </Card>
      </div>

      <div className="grid grid-2">
        <Card
          title="השבוע במבט אחד"
          subtitle={
            hebrewToday
              ? `${hebrewToday.label}${hebrewToday.holiday ? ` · ${hebrewToday.holiday}` : ""}`
              : "שעות עבודה לפי יום"
          }
          actions={
            <Badge tone={backup?.enabled ? "ok" : "neutral"}>
              {backup?.enabled ? "גיבוי פעיל" : "ללא גיבוי אוטומטי"}
            </Badge>
          }
        >
          {weekData.length > 0 ? (
            <BarChart data={weekData} format={fmtHM} goalSeconds={goalSeconds} />
          ) : (
            <Empty title="אין נתונים לשבוע הזה" hint="התחילו טיימר והנתונים יופיעו כאן." />
          )}
        </Card>

        <Card
          title="רשומות אחרונות"
          actions={
            <Button size="sm" variant="ghost" onClick={() => navigate("entries")}>
              ליומן המלא
            </Button>
          }
          bodyClass="flush"
        >
          {recent.length === 0 ? (
            <Empty
              icon="clock"
              title="עוד אין רשומות"
              hint="לחצו על התחל עבודה בלוח הבקרה והרשומה הראשונה תיווצר אוטומטית."
            />
          ) : (
            <div className="list">
              {recent.map((entry) => (
                <div className="list-row" key={entry.id}>
                  <div className="list-main">
                    <strong>{entry.projectName ?? "ללא פרויקט"}</strong>
                    <span>
                      {relativeDay(entry.startedAt)} · {fmtTime(entry.startedAt)}
                      {entry.endedAt ? `–${fmtTime(entry.endedAt)}` : " · פעיל"}
                      {entry.description ? ` · ${entry.description}` : ""}
                    </span>
                  </div>
                  <div className="list-meta">
                    <strong>{fmtHM(entry.durationSec)}</strong>
                    <span>{fmtMoney(entry.amount, currency)}</span>
                  </div>
                </div>
              ))}
            </div>
          )}
        </Card>
      </div>
    </div>
  );
}
