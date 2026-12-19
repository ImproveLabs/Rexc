#!/usr/bin/env node
// Runs the mitata-backed wasm floors headless in Playwright Chromium, Firefox, and WebKit.
// Usage: node bench/browser.mjs [--browsers=chromium,firefox,webkit] [--quick] [--filter=regex]
import { createServer } from "node:http";
import { existsSync, readFileSync } from "node:fs";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, firefox, webkit } from "playwright";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = resolve(here, "..");
const args = process.argv.slice(2);
const quick = args.includes("--quick");
const filter = args.find((a) => a.startsWith("--filter="))?.slice(9) ?? null;
const browsersArg = args.find((a) => a.startsWith("--browsers="))?.slice(11);
const wanted = browsersArg ? browsersArg.split(",") : ["chromium", "firefox", "webkit"];

const MIME = {
  ".html": "text/html; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".wasm": "application/wasm",
  ".json": "application/json",
};

const server = createServer((req, res) => {
  const urlPath = decodeURIComponent((req.url ?? "/").split("?")[0]);
  if (urlPath.includes("..")) {
    res.writeHead(400);
    res.end("bad path");
    return;
  }
  const full = join(root, urlPath.replace(/^\/+/, ""));
  if (!existsSync(full)) {
    res.writeHead(404);
    res.end("not found: " + urlPath);
    return;
  }
  res.writeHead(200, {
    "Content-Type": MIME[extname(full)] ?? "application/octet-stream",
    "Cross-Origin-Opener-Policy": "same-origin",
    "Cross-Origin-Embedder-Policy": "require-corp",
    "Cache-Control": "no-store",
  });
  res.end(readFileSync(full));
});

await new Promise((r) => server.listen(0, "127.0.0.1", r));
const { port } = server.address();
const engines = { chromium, firefox, webkit };
const outputs = [];

try {
  for (const name of wanted) {
    const engine = engines[name];
    if (!engine) throw new Error(`Unknown browser: ${name}`);
    const platform = `wasm-${name}`;
    console.error(`Launching headless Playwright ${name} (${platform})...`);
    const browser = await engine.launch({ headless: true });
    let timer;
    try {
      const context = await browser.newContext();
      const page = await context.newPage();
      let resolveDone, rejectDone;
      const donePromise = new Promise((res, rej) => { resolveDone = res; rejectDone = rej; });
      timer = setTimeout(() => rejectDone(new Error(`${name} timed out after 20m`)), 20 * 60_000);
      await page.exposeFunction("__floorDone", (payload) => {
        clearTimeout(timer);
        resolveDone(payload);
      });
      page.on("pageerror", (err) => {
        console.error(`[${name} pageerror]`, err);
        clearTimeout(timer);
        rejectDone(err);
      });
      page.on("console", (msg) => {
        const text = msg.text();
        if (text.startsWith("[floor] ")) console.error(`[${name}] ${text.slice(8)}`);
      });
      const qs = new URLSearchParams({ platform });
      if (quick) qs.set("quick", "1");
      if (filter) qs.set("filter", filter);
      await page.bringToFront();
      await page.goto(`http://127.0.0.1:${port}/browser/index.html?${qs.toString()}`);
      const raw = await donePromise;
      const parsed = JSON.parse(raw);
      if (parsed.error) {
        throw new Error(`${name} failed: ${parsed.error}\n${parsed.stack ?? ""}`);
      }
      console.error(`  ${platform}: ${parsed.cases.length} cases (builtins=${parsed.builtins}, coi=${parsed.crossOriginIsolated}, timerStep=${parsed.timerStepMs?.toFixed(3)}ms)`);
      outputs.push({ browser: name, browserVersion: browser.version(), platform, ...parsed });
    } finally {
      clearTimeout(timer);
      await browser.close();
    }
  }
} finally {
  server.close();
}

console.log(JSON.stringify({ browsers: outputs }));
