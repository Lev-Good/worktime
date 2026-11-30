import { useEffect, useMemo, useState } from "react";
import { api, errorText } from "../lib/api";
import { useApp } from "../lib/store";
import type { Payment, PaymentInput } from "../lib/types";
import { Badge, Button, Card, Empty, Field, IconButton, Input, Modal, Select, Stat, Textarea, Toggle } from "../components/ui";
import { Icon } from "../components/Icon";
import { CURRENCY_OPTIONS, fmtDate, fmtHM, fmtMoney, localDateOf, nowInputDateTime, normalizeDateTime, todayISO } from "../lib/format";

const METHODS = [
  { value: "bank", label: "העברה בנקאית" },
  { value: "cash", label: "מזומן" },
  { value: "credit", label: "כרטיס אשראי" },
  { value: "bit", label: "ביט / פייבוקס" },
  { value: "check", label: "צ׳ק" },
  { value: "other", label: "אחר" },
];

function methodLabel(value: string): string {
  return METHODS.find((method) => method.value === value)?.label ?? (value || "—");
}

export default function Payments() {
  const { currency, clients, projects, profiles, notify, reloadKey } = useApp();
  const [items, setItems] = useState<Payment[]>([]);
  const [draft, setDraft] = useState<PaymentInput | null>(null);
  const [saving, setSaving] = useState(false);
  // A deleted payment can be re-recorded, which also re-settles the hours it had covered.
  const [deleted, setDeleted] = useState<Payment | null>(null);

  const load = () => {
    api
      .payments()
      .then(setItems)
      .catch((error) => notify(errorText(error), "error"));
  };

  useEffect(load, [reloadKey]);

  const month = todayISO().slice(0, 7);
  // Stamps are UTC now, so "this month" has to be decided on the local day the payment was
  // recorded on: a payment at 00:30 on the 1st is still the previous month in UTC.
  const thisMonth = items.filter((payment) => localDateOf(payment.paidAt).slice(0, 7) === month);
  // Every total is in the profile's currency: a payment in dollars is added as what it was
  // worth at the rate recorded with it, not as the digits the client typed.
  const total = items.reduce((sum, payment) => sum + payment.baseAmount, 0);
  const monthTotal = thisMonth.reduce((sum, payment) => sum + payment.baseAmount, 0);
  const unpaidByClient = useMemo(
    () => clients.filter((client) => client.unpaidAmount > 0).sort((a, b) => b.unpaidAmount - a.unpaidAmount),
    [clients]
  );
  const unpaidTotal = unpaidByClient.reduce((sum, client) => sum + client.unpaidAmount, 0);

  const daysOpen = (value: string | null) => {
    if (!value) return 0;
    const started = new Date(`${localDateOf(value)}T00:00:00`);
    if (Number.isNaN(started.getTime())) return 0;
    return Math.max(0, Math.floor((Date.now() - started.getTime()) / 86_400_000));
  };
  // Ageing is per client: the debt is as old as its oldest unpaid entry, which is the number
  // that decides whether it is worth chasing now.
  const aging = useMemo(() => {
    const buckets = { recent: 0, mid: 0, old: 0 };
    for (const client of unpaidByClient) {
      const days = daysOpen(client.oldestUnpaidAt);
      if (days > 60) buckets.old += client.unpaidAmount;
      else if (days > 30) buckets.mid += client.unpaidAmount;
      else buckets.recent += client.unpaidAmount;
    }
    return buckets;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [unpaidByClient]);
  // Payments are stored in the active profile's currency, so the form and its summary must use
  // that one and not the machine-wide default, which can differ.
  const activeCurrency = profiles.find((profile) => profile.isActive)?.currency || currency;

  const save = async () => {
    if (!draft) return;
    if (!Number.isFinite(draft.amount) || draft.amount <= 0) {
      notify("יש להזין סכום חיובי", "error");
      return;
    }
    setSaving(true);
    try {
      const result = await api.savePayment({
        ...draft,
        paidAt: normalizeDateTime(draft.paidAt),
      });
      setDraft(null);
      // A payment can be larger than the open entries it manages to close. Say how much was
      // left over instead of letting the open debt look unchanged for no explained reason.
      notify(
        result.uncovered > 0
          ? `התשלום נרשם · ${fmtMoney(result.uncovered, activeCurrency)} ממנו לא כוסו ברשומות פתוחות`
          : "התשלום נרשם"
      );
      load();
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setSaving(false);
    }
  };

  const remove = async (payment: Payment) => {
    if (!window.confirm("למחוק את רשומת התשלום? השעות שהוא סגר יחזרו להיות פתוחות.")) return;
    try {
      await api.deletePayment(payment.id);
      setDeleted(payment);
      notify("התשלום נמחק");
      load();
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  const undoDelete = async () => {
    if (!deleted) return;
    try {
      await api.savePayment({
        clientId: deleted.clientId,
        projectId: deleted.projectId,
        amount: deleted.amount,
        currency: deleted.currency,
        rateToBase: deleted.rateToBase,
        method: deleted.method,
        note: deleted.note,
        paidAt: deleted.paidAt,
        markEntriesPaid: true,
      });
      setDeleted(null);
      notify("התשלום שוחזר");
      load();
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  const exportLedger = async () => {
    try {
      const path = await api.exportPayments("2000-01-01", todayISO());
      notify(`ספר התשלומים נשמר: ${path}`);
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  const openNew = (clientId?: string) => {
    const client = clients.find((item) => item.id === clientId);
    setDraft({
      id: null,
      clientId: clientId ?? null,
      projectId: null,
      amount: 0,
      currency: client?.currency || activeCurrency,
      rateToBase: client?.currencyRate || 1,
      method: "bank",
      note: "",
      paidAt: nowInputDateTime(),
      markEntriesPaid: Boolean(clientId),
    });
  };

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1 className="page-title">תשלומים</h1>
          <p className="page-sub">מעקב אחרי הכנסות, סגירת חיובים פתוחים והיסטוריית תשלומים</p>
        </div>
        <div className="page-actions">
          <Button variant="soft" icon="download" onClick={() => void exportLedger()}>
            ייצוא תשלומים
          </Button>
          <Button variant="primary" icon="plus" onClick={() => openNew()}>
            רישום תשלום
          </Button>
        </div>
      </div>

      {deleted && (
        <div className="note">
          <Icon name="info" size={16} />
          <span>
            נמחק תשלום של {fmtMoney(deleted.amount, deleted.currency)}. השעות שנסתרו חזרו לפתוחות.
          </span>
          <Button size="sm" variant="soft" onClick={() => void undoDelete()}>
            בטל מחיקה
          </Button>
          <Button size="sm" variant="ghost" onClick={() => setDeleted(null)}>
            סגור
          </Button>
        </div>
      )}

      <div className="grid grid-3">
        <Stat label="סה״כ התקבל" value={fmtMoney(total, currency)} sub={`${items.length} תשלומים`} tone="ok" />
        <Stat
          label="התקבל החודש"
          value={fmtMoney(monthTotal, currency)}
          sub={new Date().toLocaleDateString("he-IL", { month: "long", year: "numeric" })}
        />
        <Stat
          label="חובות פתוחים"
          value={fmtMoney(unpaidTotal, currency)}
          sub={`${unpaidByClient.length} לקוחות`}
          tone={unpaidTotal > 0 ? "warn" : undefined}
        />
      </div>

      <div className="grid grid-2">
        <Card title="תשלומים אחרונים" bodyClass="flush">
          {items.length === 0 ? (
            <Empty
              icon="wallet"
              title="עוד לא נרשמו תשלומים"
              hint="כשמתקבל כסף מלקוח, רשמו אותו כאן ואפשר לסמן אילו שעות נסגרו."
              action={
                <Button variant="soft" icon="plus" onClick={() => openNew()}>
                  רישום תשלום
                </Button>
              }
            />
          ) : (
            <div className="table-wrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>תאריך</th>
                    <th>לקוח / פרויקט</th>
                    <th>אמצעי</th>
                    <th className="num">סכום</th>
                    <th />
                  </tr>
                </thead>
                <tbody>
                  {items.map((payment) => (
                    <tr key={payment.id}>
                      <td className="nowrap">{fmtDate(payment.paidAt)}</td>
                      <td>
                        <div className="cell-title">
                          <span className="strong">{payment.clientName ?? "ללא לקוח"}</span>
                          <small>{payment.projectName ?? "ללא פרויקט"}</small>
                        </div>
                      </td>
                      <td>{methodLabel(payment.method)}</td>
                      <td className="num strong">
                        {fmtMoney(payment.amount, payment.currency)}
                        {payment.currency !== activeCurrency && (
                          <span className="muted small" style={{ display: "block" }}>
                            = {fmtMoney(payment.baseAmount, activeCurrency)}
                          </span>
                        )}
                      </td>
                      <td>
                        <div className="row-actions">
                          <IconButton icon="trash" label="מחיקה" onClick={() => void remove(payment)} />
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>

        <Card title="חובות פתוחים" subtitle="לפי לקוח ולפי גיל החוב">
          {unpaidByClient.length > 0 && (
            <div className="row" style={{ flexWrap: "wrap", gap: 8, marginBottom: 12 }}>
              <Badge tone="neutral">עד 30 יום · {fmtMoney(aging.recent, activeCurrency)}</Badge>
              <Badge tone="warn">31–60 יום · {fmtMoney(aging.mid, activeCurrency)}</Badge>
              <Badge tone="danger">מעל 60 יום · {fmtMoney(aging.old, activeCurrency)}</Badge>
            </div>
          )}
          {unpaidByClient.length === 0 ? (
            <Empty icon="check" title="אין חובות פתוחים" hint="כל השעות המחויבות סומנו כשולמו." />
          ) : (
            <div className="list">
              {unpaidByClient.map((client) => (
                <div className="list-row" key={client.id}>
                  <span className="avatar" style={{ background: "linear-gradient(140deg,#ffb86b,#ff758f)" }}>
                    {client.name.slice(0, 1)}
                  </span>
                  <div className="list-main">
                    <strong>{client.name}</strong>
                    <span>{fmtHM(client.totalSeconds)} שעות מתועדות</span>
                    {client.oldestUnpaidAt && (
                      <span>
                        הוותיק ביותר מלפני {daysOpen(client.oldestUnpaidAt)} ימים ·{" "}
                        {fmtDate(client.oldestUnpaidAt)}
                      </span>
                    )}
                  </div>
                  <div className="list-meta">
                    <strong>{fmtMoney(client.unpaidAmount, currency)}</strong>
                    <Badge tone="warn">פתוח</Badge>
                  </div>
                  <Button size="sm" variant="soft" onClick={() => openNew(client.id)}>
                    סגירה
                  </Button>
                </div>
              ))}
            </div>
          )}
        </Card>
      </div>

      <Modal
        open={draft !== null}
        title="רישום תשלום"
        subtitle="אפשר לסמן אוטומטית את השעות המחויבות שהסכום מכסה, מהוותיקה לחדשה."
        onClose={() => setDraft(null)}
        footer={
          <>
            <Button variant="primary" loading={saving} onClick={() => void save()}>
              שמירה
            </Button>
            <Button variant="ghost" onClick={() => setDraft(null)}>
              ביטול
            </Button>
          </>
        }
      >
        {draft && (
          <div className="form-grid">
            <Field label="לקוח">
              <Select
                value={draft.clientId ?? ""}
                placeholder="ללא לקוח"
                options={clients.map((client) => ({ value: client.id, label: client.name }))}
                onChange={(event) => {
                  const client = clients.find((item) => item.id === event.target.value);
                  setDraft({
                    ...draft,
                    clientId: event.target.value || null,
                    currency: client?.currency || activeCurrency,
                    rateToBase: client?.currencyRate || 1,
                  });
                }}
              />
            </Field>
            <Field label="פרויקט">
              <Select
                value={draft.projectId ?? ""}
                placeholder="ללא פרויקט"
                options={projects
                  .filter((project) => !draft.clientId || project.clientId === draft.clientId)
                  .map((project) => ({ value: project.id, label: project.name }))}
                onChange={(event) => setDraft({ ...draft, projectId: event.target.value || null })}
              />
            </Field>
            <Field label={`סכום (${draft.currency || activeCurrency})`}>
              <Input
                type="number"
                min={0}
                step="1"
                autoFocus
                value={draft.amount || ""}
                onChange={(event) => setDraft({ ...draft, amount: Number(event.target.value) })}
              />
            </Field>
            <Field label="מטבע">
              <Select
                value={draft.currency || activeCurrency}
                options={CURRENCY_OPTIONS}
                onChange={(event) => setDraft({ ...draft, currency: event.target.value, rateToBase: 1 })}
              />
            </Field>
            {(draft.currency || activeCurrency) !== activeCurrency && (
              <Field
                label={`שער המרה (1 ${draft.currency} = ? ${activeCurrency})`}
                hint="נשמר עם התשלום; הסכום מומר פעם אחת ולא מחושב מחדש"
              >
                <Input
                  type="number"
                  min={0}
                  step="0.01"
                  value={draft.rateToBase ?? 1}
                  onChange={(event) =>
                    setDraft({ ...draft, rateToBase: Number(event.target.value) || 0 })
                  }
                />
              </Field>
            )}
            <Field label="אמצעי תשלום">
              <Select
                value={draft.method}
                options={METHODS}
                onChange={(event) => setDraft({ ...draft, method: event.target.value })}
              />
            </Field>
            <Field label="תאריך תשלום">
              <Input
                type="datetime-local"
                value={draft.paidAt}
                onChange={(event) => setDraft({ ...draft, paidAt: event.target.value })}
              />
            </Field>
            <Field label="הערה">
              <Textarea
                value={draft.note}
                onChange={(event) => setDraft({ ...draft, note: event.target.value })}
                placeholder="מספר אסמכתא, תנאי תשלום…"
                style={{ minHeight: 60 }}
              />
            </Field>
            <div className="span-2">
              <Toggle
                checked={draft.markEntriesPaid}
                onChange={(value) => setDraft({ ...draft, markEntriesPaid: value })}
                label="לסמן כשולמו את השעות שהסכום מכסה"
                hint="סוגר מהוותיקה לחדשה עד גובה הסכום; רשומה שהסכום אינו מכסה במלואה נשארת פתוחה"
              />
            </div>
          </div>
        )}
      </Modal>
    </div>
  );
}
