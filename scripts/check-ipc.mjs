// Checks that every command the frontend invokes exists in the Tauri handler list.
//
// This is the cheapest half of an end-to-end test: a button that calls a command nobody
// registered fails only when a user clicks it, which is exactly the class of bug a release
// should never ship. The other half — layout, focus, WebView behaviour — needs a WebView
// driver (msedgedriver) and a real window, and is not covered here.
import { readFileSync } from "node:fs";

const api = readFileSync(new URL("../src/lib/api.ts", import.meta.url), "utf8");
const lib = readFileSync(new URL("../src-tauri/src/lib.rs", import.meta.url), "utf8");

const invoked = new Set(
  [...api.matchAll(/invoke(?:<[^>]+>)?\(\s*"([a-z0-9_]+)"/g)].map((match) => match[1])
);

const handlerBlock = lib.split("generate_handler![")[1];
if (!handlerBlock) {
  console.error("check-ipc: could not find generate_handler! in lib.rs");
  process.exit(1);
}
const registered = new Set(
  handlerBlock
    .split("])")[0]
    .split(",")
    .map((entry) => entry.trim().replace(/^commands::/, ""))
    .filter(Boolean)
);

const missing = [...invoked].filter((name) => !registered.has(name)).sort();
const unused = [...registered].filter((name) => !invoked.has(name)).sort();

console.log(`check-ipc: ${invoked.size} invoked commands, ${registered.size} registered`);

if (missing.length > 0) {
  console.error(`check-ipc: invoked but not registered: ${missing.join(", ")}`);
  process.exit(1);
}

// An uninvoked command is not an error (tray, menus and tests call some directly), but it is
// worth printing so a renamed command does not linger silently.
if (unused.length > 0) {
  console.log(`check-ipc: registered but not invoked from the UI: ${unused.join(", ")}`);
}

console.log("check-ipc: ok");
