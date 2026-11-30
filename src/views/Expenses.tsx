import { useEffect, useMemo, useState } from "react";
import { api, errorText } from "../lib/api";
import { useApp } from "../lib/store";
import type { Expense, ExpenseInput } from "../lib/types";
import {
  Badge,
  Button,
  Card,
  Empty,
  Field,
  IconButton,
  Input,
  Modal,
  Select,
  Stat,
  Textarea,
} from "../components/ui";
import { Icon } from "../components/Icon";
import {
  fmtDate,
  fmtMoney,
  localDateOf,
  nowInputDateTime,
  normalizeDateTime,
  toInputDateTime,
  todayISO,
} from "../lib/format";

const CATEGORIES = [
  { value: "software", label: "תוכנה ומנויים" },
  { value: "equipment", label: "ציוד" },
  { value: "travel", label: "נסיעות" },
  { value: "marketing", label: "שיווק ופרסום" },
  { value: "office", label: "משרד והוצאות שוטפות" },
  { value: "contractor", label: "קבלנים ופרילנסרים" },
  { value: "other", label: "אחר" },
];

function categoryLabel(value: string): string {
  return CATEGORIES.find((category) => category.value === value)?.label ?? (value || "אחר");
}

function emptyDraft(): ExpenseInput {
  return {
    id: null,
    projectId: null,
    clientId: null,
    category: "software",
    description: "",
    amount: 0,
    spentAt: nowInputDateTime(),
  };
}

export default function Expenses() {
  const { currency, projects, notify, reloadKey, profiles } = useApp();
  const [items, setItems] = useState<Expense[]>([]);
  const [draft, setDraft] = useState<ExpenseInput | null>(null);
  const [saving, setSaving] = useState(false);
  // Kept after a delete so the row can be brought back from the trash.
  const [deleted, setDeleted] = useState<Expense | null>(null);

  const activeCurrency = profiles.find((profile) => profile.isActive)?.currency || currency;

  const load = () => {
    api
      .expenses()
      .then(setItems)
      .catch((error) => notify(errorText(error), "error"));
  };

  useEffect(load, [reloadKey]);

  const month = todayISO().slice(0, 7);
  const total = useMemo(() => items.reduce((sum, item) => sum + item.amount, 0), [items]);
  const monthTotal = useMemo(
    () =>
      items
        // The stored stamp is UTC; the month that matters is the local one it was typed in.
        .filter((item) => localDateOf(item.spentAt).slice(0, 7) === month)
        .reduce((sum, item) => sum + item.amount, 0),
    [items, month]
  );
  const byCategory = useMemo(() => {
    const map = new Map<string, number>();
    for (const item of items) {
      map.set(item.category, (map.get(item.category) ?? 0) + item.amount);
    }
    return [...map.entries()].sort((a, b) => b[1] - a[1]).slice(0, 4);
  }, [items]);

  const save = async () => {
    if (!draft) return;
    if (!Number.isFinite(draft.amount) || draft.amount <= 0) {
      notify("יש להזין סכום חיובי", "error");
      return;
    }
    setSaving(true);
    try {
      await api.saveExpense({ ...draft, spentAt: normalizeDateTime(draft.spentAt) });
      setDraft(null);
      notify("ההוצאה נרשמה");
      load();
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setSaving(false);
    }
  };

  const remove = async (expense: Expense) => {
    if (!window.confirm(`למחוק את ההוצאה "${expense.description || categoryLabel(expense.category)}"?`))
      return;
    try {
      await api.deleteExpense(expense.id);
      setDeleted(expense);
      notify("ההוצאה נמחקה");
      load();
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  const undoDelete = async () => {
    if (!deleted) return;
    try {
      await api.restoreExpense(deleted.id);
      setDeleted(null);
      notify("ההוצאה שוחזרה");
      load();
    } catch (error) {
      notify(errorText(error), "error");
    }
  };

  const edit = (expense: Expense) =>
    setDraft({
      id: expense.id,
      projectId: expense.projectId,
      clientId: expense.clientId,
      category: expense.category || "other",
      description: expense.description,
      amount: expense.amount,
      spentAt: toInputDateTime(expense.spentAt),
    });

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1 className="page-title">הוצאות</h1>
          <p className="page-sub">
            הכסף שיצא — שכירות, תוכנות, נסיעות וקבלנים. בלעדיו "רווח" הוא רק מילה.
          </p>
        </div>
        <div className="page-actions">
          <Button variant="primary" icon="plus" onClick={() => setDraft(emptyDraft())}>
            הוצאה חדשה
          </Button>
        </div>
      </div>

      {deleted && (
        <div className="note">
          <Icon name="info" size={16} />
          <span>
            נמחקה הוצאה של {fmtMoney(deleted.amount, activeCurrency)}. הרווח החודשי חושב מחדש.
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
        <Stat
          label="החודש"
          value={fmtMoney(monthTotal, activeCurrency)}
          sub={new Date().toLocaleDateString("he-IL", { month: "long", year: "numeric" })}
          tone="warn"
        />
        <Stat label="סה״כ הוצאות" value={fmtMoney(total, activeCurrency)} sub={`${items.length} רשומות`} />
        <Card title="לפי קטגוריה" className="card-flat">
          {byCategory.length === 0 ? (
            <span className="muted small">אין עדיין הוצאות</span>
          ) : (
            <div className="stack" style={{ gap: 6 }}>
              {byCategory.map(([category, amount]) => (
                <div className="row" key={category} style={{ justifyContent: "space-between" }}>
                  <span className="small">{categoryLabel(category)}</span>
                  <strong className="small">{fmtMoney(amount, activeCurrency)}</strong>
                </div>
              ))}
            </div>
          )}
        </Card>
      </div>

      <Card title="כל ההוצאות" bodyClass="flush">
        {items.length === 0 ? (
          <Empty
            icon="download"
            title="עוד לא נרשמו הוצאות"
            hint="רשמו הוצאה אחת — והדוח החודשי יתחיל להראות רווח ולא רק הכנסות."
            action={
              <Button variant="soft" icon="plus" onClick={() => setDraft(emptyDraft())}>
                הוספת הוצאה
              </Button>
            }
          />
        ) : (
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>תאריך</th>
                  <th>קטגוריה</th>
                  <th>פירוט</th>
                  <th>פרויקט / לקוח</th>
                  <th className="num">סכום</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {items.map((expense) => (
                  <tr key={expense.id}>
                    <td className="nowrap">{fmtDate(expense.spentAt)}</td>
                    <td>
                      <Badge tone="neutral">{categoryLabel(expense.category)}</Badge>
                    </td>
                    <td>{expense.description || "—"}</td>
                    <td className="muted small">
                      {[expense.projectName, expense.clientName].filter(Boolean).join(" · ") || "—"}
                    </td>
                    <td className="num strong">{fmtMoney(expense.amount, activeCurrency)}</td>
                    <td>
                      <div className="row-actions">
                        <IconButton icon="edit" label="עריכה" onClick={() => edit(expense)} />
                        <IconButton icon="trash" label="מחיקה" onClick={() => void remove(expense)} />
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      <Modal
        open={draft !== null}
        title={draft?.id ? "עריכת הוצאה" : "הוצאה חדשה"}
        subtitle="הוצאה מצומצמת מההכנסה בחישוב הרווח, גם אם אינה משויכת לפרויקט."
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
            <Field label="תאריך">
              <Input
                type="datetime-local"
                value={draft.spentAt}
                onChange={(event) => setDraft({ ...draft, spentAt: event.target.value })}
              />
            </Field>
            <Field label="סכום">
              <Input
                type="number"
                min={0}
                step="0.01"
                value={draft.amount || ""}
                onChange={(event) => setDraft({ ...draft, amount: Number(event.target.value) })}
              />
            </Field>
            <Field label="קטגוריה">
              <Select
                value={draft.category}
                options={CATEGORIES}
                onChange={(event) => setDraft({ ...draft, category: event.target.value })}
              />
            </Field>
            <Field label="פרויקט" hint="לא חובה — משייכת את ההוצאה לפרויקט וללקוח שלו">
              <Select
                value={draft.projectId ?? ""}
                options={[
                  { value: "", label: "ללא פרויקט" },
                  ...projects.map((project) => ({ value: project.id, label: project.name })),
                ]}
                onChange={(event) => {
                  const projectId = event.target.value || null;
                  const project = projects.find((item) => item.id === projectId);
                  setDraft({ ...draft, projectId, clientId: project?.clientId ?? null });
                }}
              />
            </Field>
            <Field label="פירוט" className="span-2">
              <Textarea
                value={draft.description}
                onChange={(event) => setDraft({ ...draft, description: event.target.value })}
                placeholder="לדוגמה: מנוי Figma לחודש נובמבר"
              />
            </Field>
          </div>
        )}
      </Modal>
    </div>
  );
}
