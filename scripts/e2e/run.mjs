// End-to-end run against the real app window.
//
// The layers below the UI are covered by `cargo test`, and `check:ipc` proves the command
// names line up — neither proves a button does what its label says. This runner starts the
// real dev build with WebView2's DevTools port open, points it at a throwaway data folder and
// lets a suite click through the window, so the UI, the IPC contract and SQLite are all
// exercised together.
//
// What it deliberately does:
//   * binds vite to 127.0.0.1:1420 (the devUrl baked into the debug build),
//   * sets WORKTIME_E2E=1 so the app skips the single-instance guard and uses
//     WORKTIME_DATA_DIR instead of %APPDATA%\com.levgood.worktime,
//   * keeps its database, backups and log under one temporary folder and prints the path,
//   * stops only the processes it started, by PID.
//
// What it does not do: touch the real profile, publish anything, or build an installer.

import { spawn } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { mainPage, sleep } from "./cdp.mjs";

const root = resolve(import.meta.dirname, "../..");
const tauriDir = join(root, "src-tauri");
const binary = join(tauriDir, "target", "debug", "worktime.exe");
const devPort = 1420;
const devUrl = `http://localhost:${devPort}`;
const runtime = join(tmpdir(), "worktime-e2e", String(Date.now()));
const dataDir = join(runtime, "data");

const log = [];
let vite = null;
let app = null;
let cdpPort = null;

function start(file, args, options = {}) {
  const { echo, ...spawnOptions } = options;
  const child = spawn(file, args, {
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
    ...spawnOptions,
  });
  const collect = (chunk) => {
    const text = chunk.toString();
    log.push(`[${file}] ${text}`);
    // A first build takes minutes, and silence for minutes looks like a hang.
    if (echo) process.stdout.write(text);
  };
  child.stdout?.on("data", collect);
  child.stderr?.on("data", collect);
  return child;
}

async function waitForHttp(url, timeoutMs = 60000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      await fetch(url, { signal: AbortSignal.timeout(1500) });
      return;
    } catch {
      await sleep(250);
    }
  }
  throw new Error(`הכתובת ${url} לא עלתה בזמן`);
}

async function portBusy(port) {
  try {
    await fetch(`http://127.0.0.1:${port}/`, { signal: AbortSignal.timeout(700) });
    return true;
  } catch {
    return false;
  }
}

async function freePort() {
  const { createServer } = await import("node:net");
  const server = createServer();
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const { port } = server.address();
  await new Promise((done) => server.close(done));
  return port;
}

async function build() {
  process.stdout.write("בונה את גרסת הפיתוח…\n");
  // The same profile settings as the documented test commands, so this build reuses their
  // artifacts instead of recompiling every dependency into a different fingerprint.
  const cargo = start("cargo", ["build"], {
    cwd: tauriDir,
    echo: true,
    env: { ...process.env, CARGO_PROFILE_DEV_DEBUG: "0", CARGO_INCREMENTAL: "0" },
  });
  const code = await new Promise((done) => cargo.on("exit", done));
  if (code !== 0) throw new Error(`cargo build נכשל (${code}) — ראו את הפלט למעלה`);
}

async function stopApp() {
  if (!app) return;
  // Ask the app to exit through its own command first, so the tray and the database are closed
  // the same way they are for a user; fall back to the process tree if it does not answer.
  try {
    const window = await mainPage({ timeoutMs: 3000 });
    await window.eval("window.__TAURI_INTERNALS__.invoke('quit_app')");
    window.close();
  } catch {
    // The window may already be gone; the wait below covers both cases.
  }
  for (let tick = 0; tick < 40 && app.exitCode === null; tick += 1) await sleep(100);
  if (app.exitCode === null) {
    spawn("taskkill", ["/pid", String(app.pid), "/t", "/f"], { stdio: "ignore" });
    await sleep(500);
  }
  app = null;
}

async function capture(name) {
  try {
    const window = await mainPage({ timeoutMs: 3000 });
    const shot = await window.send("Page.captureScreenshot", { format: "png" });
    const path = join(runtime, name);
    await writeFile(path, Buffer.from(shot.data, "base64"));
    window.close();
    console.log(`צילום מסך של המצב שנכשל: ${path}`);
  } catch {
    // A screenshot is a courtesy, never the reason a run fails.
  }
}

let failures = 0;
try {
  await mkdir(dataDir, { recursive: true });
  await build();

  if (await portBusy(devPort)) {
    throw new Error(
      `פורט ${devPort} תפוס — עצרו קודם שרת פיתוח (npm run dev) והריצו שוב`
    );
  }
  cdpPort = await freePort();
  process.env.WORKTIME_CDP_PORT = String(cdpPort);
  process.env.WORKTIME_DEV_URL = `http://localhost:${devPort}`;
  await writeFile(
    join(runtime, "connection.json"),
    JSON.stringify({ devUrl, cdpPort, dataDir }, null, 2)
  );

  vite = start(process.execPath, [
    join(root, "node_modules", "vite", "bin", "vite.js"),
    "--host",
    "127.0.0.1",
    "--port",
    String(devPort),
    "--strictPort",
  ]);
  await waitForHttp(`http://127.0.0.1:${devPort}/`);

  const env = {
    ...process.env,
    WORKTIME_E2E: "1",
    WORKTIME_DATA_DIR: dataDir,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${cdpPort}`,
  };
  app = start(binary, [], { cwd: tauriDir, env });
  await waitForHttp(`http://127.0.0.1:${cdpPort}/json/version`);
  await mainPage();

  const suites = process.argv.slice(2);
  for (const suite of suites.length ? suites : ["smoke"]) {
    console.log(`\n— ${suite} —`);
    const code = await new Promise((done) => {
      const child = spawn(process.execPath, [join(import.meta.dirname, `${suite}.test.mjs`)], {
        cwd: root,
        stdio: "inherit",
        env: { ...process.env, WORKTIME_CDP_PORT: String(cdpPort), WORKTIME_DEV_URL: devUrl },
      });
      // A suite that forgets to close its socket must fail the run, not hang it.
      const timer = setTimeout(() => {
        console.error(`✘ ${suite} לא הסתיים בזמן — עוצר`);
        spawn("taskkill", ["/pid", String(child.pid), "/t", "/f"], { stdio: "ignore" });
        done(1);
      }, 180000);
      child.on("exit", (value) => {
        clearTimeout(timer);
        done(value ?? 1);
      });
      child.on("error", () => {
        clearTimeout(timer);
        done(1);
      });
    });
    if (code !== 0) {
      failures += 1;
      await capture(`failure-${suite}.png`);
    }
  }
} catch (error) {
  failures += 1;
  console.error(`✘ ${error.message}`);
} finally {
  await stopApp();
  vite?.kill();
  await mkdir(runtime, { recursive: true });
  await writeFile(join(runtime, "app.log"), log.join(""));
  console.log(`\nנתוני הבדיקה (אפשר למחוק): ${dataDir}`);
  console.log(`לוג האפליקציה: ${join(runtime, "app.log")}`);
  process.exitCode = failures ? 1 : 0;
}
