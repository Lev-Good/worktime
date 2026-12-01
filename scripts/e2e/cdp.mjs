// A very small Chrome DevTools Protocol client for the WorkTime window.
//
// WebView2 speaks the same protocol as Chrome once the app is started with
// WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>; scripts/e2e/run.mjs
// sets that up. Everything below drives the real UI, so these checks fail when the React side
// and the Rust commands disagree — exactly what `check:ipc` cannot see.

// Read on every use: the runner picks a free port after this module is already imported.
const endpoint = (path) =>
  `http://127.0.0.1:${process.env.WORKTIME_CDP_PORT || 9455}${path}`;
const devUrl = () => process.env.WORKTIME_DEV_URL || "http://localhost:1420";

export class CDP {
  constructor(url) {
    this.ws = new WebSocket(url);
    this.nextId = 0;
    this.pending = new Map();
    this.closed = false;
    this.ws.onmessage = (event) => {
      const message = JSON.parse(event.data);
      const settle = message.id ? this.pending.get(message.id) : undefined;
      if (!settle) return;
      this.pending.delete(message.id);
      settle(message);
    };
    this.ws.onclose = () => {
      this.closed = true;
    };
  }

  open() {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new Error("לא ניתן להתחבר לערוץ ה-CDP (timeout)")),
        10000
      );
      this.ws.onopen = () => {
        clearTimeout(timer);
        resolve();
      };
      this.ws.onerror = () => {
        clearTimeout(timer);
        reject(new Error("לא ניתן להתחבר לערוץ ה-CDP"));
      };
    });
  }

  send(method, params = {}) {
    return new Promise((resolve, reject) => {
      const id = (this.nextId += 1);
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`CDP timeout: ${method}`));
      }, 20000);
      this.pending.set(id, (message) => {
        clearTimeout(timer);
        if (message.error) reject(new Error(`${method}: ${JSON.stringify(message.error)}`));
        else resolve(message.result);
      });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async eval(expression) {
    const result = await this.send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
      includeCommandLineAPI: true,
    });
    if (result.exceptionDetails) {
      const detail = result.exceptionDetails.exception?.description;
      throw new Error(detail || JSON.stringify(result.exceptionDetails));
    }
    return result.result?.value;
  }

  close() {
    if (!this.closed) this.ws.close();
  }
}

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function findTarget() {
  const response = await fetch(endpoint("/json"), { signal: AbortSignal.timeout(2000) });
  const targets = await response.json();
  const wanted = devUrl();
  return targets.find((target) => target.type === "page" && target.url.startsWith(wanted));
}

let current = null;

/// Attaches to the app's main window and waits until the shell is mounted — a mounted shell
/// means `bootstrap` already answered, so the first check starts from a loaded screen.
export async function mainPage({ timeoutMs = 60000 } = {}) {
  const deadline = Date.now() + timeoutMs;
  let lastError = null;
  while (Date.now() < deadline) {
    try {
      const target = await findTarget();
      if (target) {
        const page = new CDP(target.webSocketDebuggerUrl);
        await page.open();
        for (let attempt = 0; attempt < 80; attempt += 1) {
          try {
            if (await page.eval("Boolean(document.querySelector('.app'))")) {
              current = page;
              return page;
            }
          } catch {
            // The document can still be swapping while the page loads.
          }
          await sleep(150);
        }
        page.close();
      }
    } catch (error) {
      lastError = error;
    }
    await sleep(300);
  }
  throw new Error(
    `לא נמצא חלון WorkTime ב־CDP (${endpoint("/json")})${lastError ? `: ${lastError.message}` : ""}`
  );
}

function page() {
  if (!current) throw new Error("mainPage() טרם נקרא");
  return current;
}

/// Releases the socket, otherwise a suite keeps the node process alive after its last check.
export function close() {
  current?.close();
  current = null;
}

export function read(expression) {
  return page().eval(expression);
}

/// The raw IPC channel, used as ground truth: "the screen shows it" and "the database has it"
/// are two different claims and both are worth checking.
export function invoke(command, args = {}) {
  return read(`window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`);
}

export async function waitFor(expression, expected = true, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  let seen;
  while (Date.now() < deadline) {
    try {
      seen = await read(expression);
      if (typeof expected === "function" ? expected(seen) : Object.is(seen, expected)) return seen;
    } catch (error) {
      seen = `שגיאה: ${error.message}`;
    }
    await sleep(120);
  }
  throw new Error(`לא התקיים: ${expression} (מצב נוכחי: ${JSON.stringify(seen)})`);
}

export async function expect(name, expression, expected = true) {
  const value = await waitFor(expression, expected);
  console.log(`✔ ${name}`);
  return value;
}

export async function clickText(text, selector = "button") {
  const clicked = await read(`(() => {
    const element = [...document.querySelectorAll(${JSON.stringify(selector)})]
      .find((node) => node.innerText.trim() === ${JSON.stringify(text)});
    if (!element) return false;
    element.click();
    return true;
  })()`);
  if (!clicked) throw new Error(`לא נמצא אלמנט "${text}" (${selector})`);
  await sleep(120);
}

/// Fills a field by its visible label, the way a person finds it, and fires the events React
/// listens to (a plain `element.value = ...` would not reach the component state).
export async function fillLabel(label, value) {
  const filled = await read(`(() => {
    const field = [...document.querySelectorAll("label.field")]
      .find((node) => (node.querySelector(".field-label")?.innerText || "").trim().startsWith(${JSON.stringify(label)}));
    if (!field) return false;
    const element = field.querySelector("input, select, textarea");
    if (!element) return false;
    const prototype = element.tagName === "SELECT" ? HTMLSelectElement.prototype
      : element.tagName === "TEXTAREA" ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
    Object.getOwnPropertyDescriptor(prototype, "value").set.call(element, ${JSON.stringify(String(value))});
    element.dispatchEvent(new Event("input", { bubbles: true }));
    element.dispatchEvent(new Event("change", { bubbles: true }));
    return true;
  })()`);
  if (!filled) throw new Error(`לא נמצא שדה "${label}"`);
  await sleep(80);
}

/// Uses the sidebar, which is also the only way the user gets between screens.
export async function navigate(label) {
  await clickText(label, ".nav-item");
  await waitFor(`document.querySelector(".topbar-title strong")?.innerText`, label);
}
