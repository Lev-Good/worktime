import { useEffect, useMemo, useRef, useState } from "react";
import { api, errorText } from "../lib/api";
import type { SearchHit } from "../lib/types";
import { fmtDate, fmtTime } from "../lib/format";
import { Icon } from "./Icon";
import { Modal } from "./ui";

const KIND_LABEL: Record<string, string> = {
  entry: "רשומות זמן",
  client: "לקוחות",
  project: "פרויקטים",
  expense: "הוצאות",
  payment: "תשלומים",
};

const KIND_ICON: Record<string, "clock" | "users" | "folder" | "download" | "wallet"> = {
  entry: "clock",
  client: "users",
  project: "folder",
  expense: "download",
  payment: "wallet",
};

/**
 * One box for the whole app: Ctrl+K — or the magnifier in the top bar — searches notes,
 * clients, projects, expenses and payments, and opens the screen a hit belongs to.
 */
export default function SearchPalette({
  open,
  onClose,
  onPick,
  notify,
}: {
  open: boolean;
  onClose: () => void;
  onPick: (view: string) => void;
  notify: (text: string, tone?: "ok" | "error") => void;
}) {
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [active, setActive] = useState(0);
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const ticket = useRef(0);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setHits([]);
    setActive(0);
    window.setTimeout(() => inputRef.current?.focus(), 30);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const term = query.trim();
    if (term.length < 2) {
      setHits([]);
      setBusy(false);
      return;
    }
    const current = ++ticket.current;
    setBusy(true);
    const pending = window.setTimeout(() => {
      api
        .searchAll(term)
        .then((results) => {
          // A slow answer for an older term must not replace the newer one.
          if (current !== ticket.current) return;
          setHits(results);
          setActive(0);
        })
        .catch((error) => notify(errorText(error), "error"))
        .finally(() => {
          if (current === ticket.current) setBusy(false);
        });
    }, 220);
    return () => window.clearTimeout(pending);
  }, [query, open, notify]);

  const grouped = useMemo(() => {
    const order = ["entry", "client", "project", "expense", "payment"];
    const flat: SearchHit[] = [];
    const groups: { kind: string; items: SearchHit[] }[] = [];
    for (const kind of order) {
      const items = hits.filter((hit) => hit.kind === kind);
      if (items.length === 0) continue;
      groups.push({ kind, items });
      flat.push(...items);
    }
    return { groups, flat };
  }, [hits]);

  const choose = (hit: SearchHit) => {
    onPick(hit.view);
    onClose();
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive((current) => Math.min(current + 1, Math.max(grouped.flat.length - 1, 0)));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((current) => Math.max(current - 1, 0));
    } else if (event.key === "Enter") {
      const hit = grouped.flat[active];
      if (hit) choose(hit);
    }
  };

  let index = -1;

  return (
    <Modal
      open={open}
      title="חיפוש בכל התוכנה"
      subtitle="רשומות, לקוחות, פרויקטים, הוצאות ותשלומים — Ctrl+K מכל מסך"
      onClose={onClose}
    >
      <div style={{ position: "relative" }}>
        <input
          ref={inputRef}
          className="input"
          value={query}
          placeholder="שם לקוח, מילה מהתיאור, תגית…"
          onChange={(event) => setQuery(event.target.value)}
          onKeyDown={onKeyDown}
          aria-label="חיפוש"
          style={{ paddingInlineStart: 36 }}
        />
        <span
          style={{
            position: "absolute",
            insetInlineStart: 12,
            top: 11,
            color: "var(--muted)",
            pointerEvents: "none",
          }}
        >
          <Icon name="search" size={16} />
        </span>
      </div>

      <div className="stack" style={{ marginTop: 14, gap: 14 }}>
        {query.trim().length < 2 && (
          <p className="muted small">הקלידו שתי אותיות לפחות.</p>
        )}
        {busy && query.trim().length >= 2 && (
          <p className="muted small">
            <span className="spinner" style={{ width: 12, height: 12, marginInlineEnd: 8 }} />
            מחפש…
          </p>
        )}
        {!busy && query.trim().length >= 2 && grouped.flat.length === 0 && (
          <p className="muted small">לא נמצאו תוצאות.</p>
        )}
        {grouped.groups.map((group) => (
          <div key={group.kind}>
            <div className="nav-group-label">{KIND_LABEL[group.kind] ?? group.kind}</div>
            <div className="list">
              {group.items.map((hit) => {
                index += 1;
                const position = index;
                return (
                  <button
                    key={`${hit.kind}:${hit.id}`}
                    type="button"
                    className={`list-row ${position === active ? "is-active" : ""}`}
                    style={{ width: "100%", textAlign: "start", cursor: "pointer" }}
                    onMouseEnter={() => setActive(position)}
                    onClick={() => choose(hit)}
                  >
                    <span className="list-main">
                      <strong>{hit.title}</strong>
                      <span>{hit.subtitle || KIND_LABEL[hit.kind]}</span>
                    </span>
                    <span className="list-meta">
                      <span className="muted small">
                        {hit.date ? `${fmtDate(hit.date)} ${fmtTime(hit.date)}` : ""}
                      </span>
                      <Icon name={KIND_ICON[hit.kind] ?? "search"} size={15} />
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        ))}
      </div>
    </Modal>
  );
}
