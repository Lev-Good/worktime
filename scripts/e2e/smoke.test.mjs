// The first journey a person actually takes: add a client, run the clock, stop it, and find
// the hours in the journal. Every step goes through the rendered UI; the IPC assertions below
// then confirm what the screen showed really landed in SQLite.

import { readFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import {
  clickText,
  close,
  expect,
  fillLabel,
  invoke,
  mainPage,
  navigate,
  read,
  sleep,
  waitFor,
} from "./cdp.mjs";

const root = resolve(import.meta.dirname, "../..");
const { version } = JSON.parse(await readFile(join(root, "package.json"), "utf8"));
let checks = 0;
const check = async (name, expression, expected = true) => {
  await expect(name, expression, expected);
  checks += 1;
};

try {
  await mainPage();

  await check(
    "החלון נטען ומציג את לוח הבקרה",
    "Boolean(document.querySelector('.app')) && document.body.innerText.includes('לוח בקרה')"
  );
  await check(
    "הגרסה שמוצגת היא גרסת החבילה",
    `document.body.innerText.includes(${JSON.stringify(`גרסה ${version}`)})`
  );
  await check("אין מסך שגיאה", "!document.body.innerText.includes('לא ניתן לטעון את הנתונים')");

  await navigate("לקוחות");
  await check("מסך הלקוחות ריק בהתחלה", "document.body.innerText.includes('עוד אין לקוחות')");
  await clickText("לקוח חדש");
  await waitFor("document.querySelector('[role=dialog]')?.getAttribute('aria-label')", "לקוח חדש");
  await fillLabel("שם הלקוח", "לקוח בדיקה");
  await fillLabel("תעריף שעתי", "120");
  await clickText("שמירה");
  await check("הדיאלוג נסגר אחרי שמירה", "!document.querySelector('[role=dialog]')");
  await check("הלקוח מופיע ברשימה", "document.body.innerText.includes('לקוח בדיקה')");
  await check(
    "הלקוח נשמר במסד עם התעריף",
    "window.__TAURI_INTERNALS__.invoke('list_clients').then((list) => list.length === 1 && list[0].hourlyRate === 120)"
  );

  await navigate("לוח בקרה");
  await fillLabel("מה עושים עכשיו?", "בדיקת E2E");
  await clickText("התחל עבודה");
  await check(
    "הטיימר רץ ומציג עצירה",
    "Boolean(document.querySelector('.timer-clock.is-running')) && document.body.innerText.includes('עצור וסכם')"
  );
  await check(
    "הטיימר פעיל גם בצד Rust",
    "window.__TAURI_INTERNALS__.invoke('running_timers').then((list) => list.length === 1)"
  );

  await sleep(1200);
  await clickText("עצור וסכם");
  await check(
    "הרשומה נשמרה ביומן עם התיאור",
    "window.__TAURI_INTERNALS__.invoke('list_entries', {}).then((page) => page.entries.length === 1 && page.entries[0].description === 'בדיקת E2E' && page.entries[0].durationSec >= 1)"
  );
  await check(
    "הטיימר חזר למצב ממוכן",
    "Boolean(document.querySelector('.timer-clock')) && !document.querySelector('.timer-clock.is-running')"
  );

  await navigate("יומן עבודה");
  await check("היומן מציג את הרשומה", "document.body.innerText.includes('בדיקת E2E')");

  // A reload separates "React kept it in memory" from "the row reached SQLite".
  await read("location.reload()").catch(() => undefined);
  await sleep(600);
  await waitFor("Boolean(document.querySelector('.app'))", true, 20000);
  await navigate("לקוחות");
  await check("אחרי טעינה מחדש הלקוח עדיין שם", "document.body.innerText.includes('לקוח בדיקה')");
  await navigate("יומן עבודה");
  await check("אחרי טעינה מחדש הרשומה עדיין שם", "document.body.innerText.includes('בדיקת E2E')");

  console.log(`${checks} E2E checks passed`);
} catch (error) {
  console.error(`✘ ${error.message}`);
  process.exitCode = 1;
} finally {
  close();
}
