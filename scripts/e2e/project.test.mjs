// A project is what the hours really belong to: the entry hangs off a project, and the project
// hangs off a client. This suite builds one from the UI, starts the clock from its quick-start
// chip on the dashboard, and stops it — the shortest path from "new client" to billed hours.

import {
  clickText,
  close,
  expect,
  fillLabel,
  mainPage,
  navigate,
  read,
  sleep,
  waitFor,
} from "./cdp.mjs";

const clientName = "לקוח פרויקט";
const projectName = "אתר בדיקה";
const rate = 200;
const q = (value) => JSON.stringify(value);

let checks = 0;
const check = async (name, expression, expected = true) => {
  await expect(name, expression, expected);
  checks += 1;
};

try {
  await mainPage();

  await navigate("לקוחות");
  await clickText("לקוח חדש");
  await waitFor("document.querySelector('[role=dialog]')?.getAttribute('aria-label')", "לקוח חדש");
  await fillLabel("שם הלקוח", clientName);
  await fillLabel("תעריף שעתי", String(rate));
  await clickText("שמירה");
  await check(
    "הלקוח נוצר",
    `[...document.querySelectorAll('.card')].some((card) => card.innerText.includes(${q(clientName)}))`
  );

  await navigate("פרויקטים");
  await clickText("פרויקט חדש");
  await waitFor(
    "document.querySelector('[role=dialog]')?.getAttribute('aria-label')",
    "פרויקט חדש"
  );
  // The picker reads the app-wide client list, so this is also proof that saving a client
  // reaches screens that were already mounted.
  await check(
    "טופס הפרויקט מציע את הלקוח שנוסף",
    `[...document.querySelectorAll('[role=dialog] select option')].some((option) => option.innerText === ${q(clientName)})`
  );
  const clientId = await read(
    `[...document.querySelectorAll('[role=dialog] select option')].find((option) => option.innerText === ${q(clientName)}).value`
  );
  await fillLabel("שם הפרויקט", projectName);
  await fillLabel("לקוח", clientId);
  await clickText("שמירה");
  await check("הדיאלוג נסגר", "!document.querySelector('[role=dialog]')");
  await check(
    "הפרויקט מופיע עם הלקוח שלו",
    `document.body.innerText.includes(${q(projectName)}) && document.body.innerText.includes(${q(clientName)})`
  );
  await check(
    "הפרויקט נשמר משויך ללקוח שבחרתי",
    `window.__TAURI_INTERNALS__.invoke('list_projects').then((list) => list.length === 1 && list[0].name === ${q(projectName)} && list[0].clientId === ${q(clientId)})`
  );

  await navigate("לוח בקרה");
  await check(
    "הפרויקט מוצע להתחלה מהירה",
    `[...document.querySelectorAll('.quick-projects .chip')].some((chip) => chip.innerText.trim() === ${q(projectName)})`
  );
  await clickText(projectName, ".quick-projects .chip");
  await check(
    "הטיימר רץ על הפרויקט ועל הלקוח",
    `window.__TAURI_INTERNALS__.invoke('timer').then((snapshot) => snapshot.running && snapshot.projectName === ${q(projectName)} && snapshot.clientName === ${q(clientName)} && snapshot.rate === ${rate})`
  );

  await sleep(1200);
  await clickText("עצור וסכם");
  await check(
    "הרשומה נשמרה עם הפרויקט, הלקוח והתעריף",
    `window.__TAURI_INTERNALS__.invoke('list_entries', { clientId: ${q(clientId)} }).then((page) => page.entries.length === 1 && page.entries[0].projectName === ${q(projectName)} && page.entries[0].clientName === ${q(clientName)} && page.entries[0].rate === ${rate})`
  );

  console.log(`${checks} project E2E checks passed`);
} catch (error) {
  console.error(`✘ ${error.message}`);
  process.exitCode = 1;
} finally {
  close();
}
