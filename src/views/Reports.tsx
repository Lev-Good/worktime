import { useEffect, useMemo, useState } from "react";
import { api, errorText } from "../lib/api";
import { settingNumber, useApp } from "../lib/store";
import type { Report } from "../lib/types";
import { Button, Card, Empty, Field, Input, Modal, Stat } from "../components/ui";
import { BarChart } from "../components/ui";
import { Icon } from "../components/Icon";
import { fmtHM, fmtHours, fmtMoney, startOfMonthISO, startOfWeekISO, todayISO, toISODate } from "../lib/format";

type Preset = "week" | "month" | "lastMonth" | "custom";
type Group = "day" | "client" | "project" | "tag";

function lastMonthRange() {
  const now = new Date();
  const first = new Date(now.getFullYear(), now.getMonth() - 1, 1);
  const last = new Date(now.getFullYear(), now.getMonth(), 0);
  return { from: toISODate(first), to: toISODate(last) };
}

export default function Reports() {
  const { settings, currency, notify, reloadKey } = useApp();
  const [preset, setPreset] = useState<Preset>("month");
  const [from, setFrom] = useState(startOfMonthISO());
  const [to, setTo] = useState(todayISO());
  const [group, setGroup] = useState<Group>("day");
  const [report, setReport] = useState<Report | null>(null);
  const [exporting, setExporting] = useState(false);
  const [invoiceOpen, setInvoiceOpen] = useState(false);

  const range = useMemo(() => {
    if (preset === "week") return { from: startOfWeekISO(), to: todayISO() };
    if (preset === "month") return { from: startOfMonthISO(), to: todayISO() };
    if (preset === "lastMonth") return lastMonthRange();
    return { from, to };
  }, [preset, from, to]);

  useEffect(() => {
    api
      .report(range.from, range.to)
      .then(setReport)
      .catch((error) => notify(errorText(error), "error"));
  }, [range.from, range.to, reloadKey, notify]);

  const dailyGoal = settingNumber(settings, "dailyGoalHours", 8) * 3600;
  const rows =
    group === "day"
      ? report?.byDay ?? []
      : group === "client"
        ? report?.byClient ?? []
        : group === "tag"
          ? report?.byTag ?? []
          : report?.byProject ?? [];
  const maxSeconds = Math.max(1, ...rows.map((row) => row.seconds));

  // Invoice details live in settings so the printed document does not depend on the screen.
  const businessName = settings.businessName ?? "";
  const vatRate = settingNumber(settings, "vatRate", 0);
  const invoiceSubtotal = report?.totalEarnings ?? 0;
  const invoiceVat = Math.round(invoiceSubtotal * vatRate) / 100;

  const exportCsv = async () => {
    setExporting(true);
    try {
      const path = await api.exportReport(range.from, range.to);
      notify(`הדוח נשמר בקובץ: ${path}`);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setExporting(false);
    }
  };

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1 className="page-title">דוחות וסיכומים</h1>
          <p className="page-sub">פילוח שעות והכנסות לפי יום, לקוח ופרויקט — כולל ייצוא לאקסל</p>
        </div>
        <div className="page-actions">
          <Button variant="soft" icon="download" loading={exporting} onClick={() => void exportCsv()}>
            ייצוא CSV
          </Button>
          <Button variant="primary" icon="chart" onClick={() => setInvoiceOpen(true)}>
            חשבונית / הדפסה
          </Button>
        </div>
      </div>

      <Card>
        <div className="filters">
          <div className="segmented" style={{ alignSelf: "flex-end" }}>
            {(
              [
                { value: "week", label: "השבוע" },
                { value: "month", label: "החודש" },
                { value: "lastMonth", label: "חודש קודם" },
                { value: "custom", label: "טווח" },
              ] as { value: Preset; label: string }[]
            ).map((option) => (
              <button
                key={option.value}
                type="button"
                className={preset === option.value ? "is-active" : ""}
                onClick={() => setPreset(option.value)}
              >
                {option.label}
              </button>
            ))}
          </div>
          {preset === "custom" && (
            <>
              <Field label="מתאריך">
                <Input type="date" value={from} onChange={(event) => setFrom(event.target.value)} />
              </Field>
              <Field label="עד תאריך">
                <Input
                  type="date"
                  value={to}
                  min={from}
                  onChange={(event) => setTo(event.target.value)}
                />
              </Field>
            </>
          )}
          <div className="spacer" />
          <span className="muted small">
            {range.from} ← {range.to}
          </span>
        </div>
      </Card>

      <div className="grid grid-4">
        <Stat label="סה״כ שעות" value={fmtHM(report?.totalSeconds ?? 0)} sub={`${report?.entryCount ?? 0} רשומות`} tone="accent" />
        <Stat
          label="שעות לחיוב"
          value={fmtHM(report?.billableSeconds ?? 0)}
          sub={`${fmtHours(report?.billableSeconds ?? 0)} שעות`}
        />
        <Stat label="סכום לחיוב" value={fmtMoney(report?.totalEarnings ?? 0, currency)} tone="ok" />
        <Stat
          label="ממתין לתשלום"
          value={fmtMoney(report?.unpaidEarnings ?? 0, currency)}
          sub={`שולם ${fmtMoney(report?.paidEarnings ?? 0, currency)}`}
          tone="warn"
        />
      </div>

      <div className="grid grid-4">
        <Stat
          label="הוצאות בטווח"
          value={fmtMoney(report?.totalExpenses ?? 0, currency)}
          sub="ניהול ההוצאות"
          tone="warn"
        />
        <Stat
          label="רווח"
          value={fmtMoney(report?.profit ?? 0, currency)}
          sub="הכנסות פחות הוצאות"
          tone="ok"
        />
        <Stat label="סה״כ הכנסות" value={fmtMoney(report?.totalEarnings ?? 0, currency)} />
        <Stat
          label="נטו לשעה"
          value={fmtMoney(
            report && report.totalSeconds > 0
              ? report.profit / (report.totalSeconds / 3600)
              : 0,
            currency
          )}
          sub="רווח לחלק משעת עבודה"
        />
      </div>

      <Card
        title="פילוח"
        subtitle="בחרו חתך כדי לראות איפה הזמן והכסף נמצאים"
        actions={
          <div className="segmented">
            {(
              [
                { value: "day", label: "לפי יום" },
                { value: "client", label: "לפי לקוח" },
                { value: "project", label: "לפי פרויקט" },
                { value: "tag", label: "לפי סוג עבודה" },
              ] as { value: Group; label: string }[]
            ).map((option) => (
              <button
                key={option.value}
                type="button"
                className={group === option.value ? "is-active" : ""}
                onClick={() => setGroup(option.value)}
              >
                {option.label}
              </button>
            ))}
          </div>
        }
      >
        {rows.length === 0 ? (
          <Empty icon="chart" title="אין נתונים בטווח הזה" hint="בחרו טווח אחר או התחילו לתעד עבודה." />
        ) : (
          <div className="stack" style={{ gap: 20 }}>
            {group === "day" && (
              <BarChart
                data={rows.map((row) => ({ label: row.label, seconds: row.seconds }))}
                format={fmtHM}
                goalSeconds={dailyGoal}
              />
            )}

            <div className="table-wrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>
                      {group === "day"
                        ? "תאריך"
                        : group === "client"
                          ? "לקוח"
                          : group === "tag"
                            ? "סוג עבודה"
                            : "פרויקט"}
                    </th>
                    <th className="num">שעות</th>
                    <th className="num">סכום</th>
                    <th className="num">חלק מהזמן</th>
                    <th>התפלגות</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((row) => (
                    <tr key={row.key || row.label}>
                      <td className="strong">{row.label}</td>
                      <td className="num">{fmtHM(row.seconds)}</td>
                      <td className="num">{fmtMoney(row.earnings, currency)}</td>
                      <td className="num">
                        {Math.round((row.seconds / Math.max(1, report?.totalSeconds ?? 1)) * 100)}%
                      </td>
                      <td style={{ width: 160 }}>
                        <div className="progress-bar">
                          <span style={{ width: `${Math.max(2, (row.seconds / maxSeconds) * 100)}%` }} />
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        )}
      </Card>

      <div className="note">
        <Icon name="info" size={16} />
        <span>
          הדוח מחושב לפי שעת ההתחלה של כל רשומה. קובץ ה-CSV נשמר בתיקיית WorkTime שבמסמכים, כולל
          תמיכה מלאה בעברית ובאקסל.
        </span>
      </div>

      <Modal
        open={invoiceOpen}
        title="חשבונית / דוח ללקוח"
        subtitle="הדפסה או שמירה כ-PDF מתוך חלון ההדפסה של Windows"
        onClose={() => setInvoiceOpen(false)}
        footer={
          <>
            <Button variant="primary" icon="download" onClick={() => window.print()}>
              הדפסה / שמירה כ-PDF
            </Button>
            <Button variant="ghost" onClick={() => setInvoiceOpen(false)}>
              סגור
            </Button>
          </>
        }
      >
        <div className="invoice-print">
          <div className="row" style={{ justifyContent: "space-between", alignItems: "flex-start" }}>
            <div className="stack" style={{ gap: 2 }}>
              <strong style={{ fontSize: 18 }}>{businessName || "WorkTime"}</strong>
              {settings.businessTaxId && <span className="small">ע.מ / ח.פ: {settings.businessTaxId}</span>}
              {settings.businessAddress && <span className="small">{settings.businessAddress}</span>}
              {settings.businessPhone && <span className="small">{settings.businessPhone}</span>}
            </div>
            <div className="stack" style={{ gap: 2, textAlign: "left" }}>
              <strong>דוח שעות</strong>
              <span className="small">
                {range.from} — {range.to}
              </span>
            </div>
          </div>

          <div className="divider" />

          <table className="table">
            <thead>
              <tr>
                <th>פרויקט</th>
                <th className="num">שעות</th>
                <th className="num">סכום</th>
              </tr>
            </thead>
            <tbody>
              {(report?.byProject ?? []).map((row) => (
                <tr key={row.key || row.label}>
                  <td>{row.label}</td>
                  <td className="num">{fmtHM(row.seconds)}</td>
                  <td className="num">{fmtMoney(row.earnings, currency)}</td>
                </tr>
              ))}
            </tbody>
          </table>

          <div className="stack" style={{ gap: 4, marginTop: 12, alignItems: "flex-end" }}>
            <span>
              סה״כ שעות לחיוב: <strong>{fmtHM(report?.billableSeconds ?? 0)}</strong>
            </span>
            <span>
              סכום לפני מע״מ: <strong>{fmtMoney(invoiceSubtotal, currency)}</strong>
            </span>
            {vatRate > 0 && (
              <span>
                מע״מ {vatRate}%: <strong>{fmtMoney(invoiceVat, currency)}</strong>
              </span>
            )}
            <span style={{ fontSize: 16 }}>
              לתשלום: <strong>{fmtMoney(invoiceSubtotal + invoiceVat, currency)}</strong>
            </span>
          </div>

          {settings.invoiceNote && (
            <p className="muted small" style={{ marginTop: 16 }}>
              {settings.invoiceNote}
            </p>
          )}
        </div>
      </Modal>
    </div>
  );
}
