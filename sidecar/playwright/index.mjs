#!/usr/bin/env node
/**
 * get-hired Playwright browser sidecar.
 *
 * Driven over newline-delimited JSON on stdin/stdout from the Rust `apply` crate.
 * Runs at most one Chromium instance per process to keep RAM bounded on 8GB machines.
 * Detects CAPTCHA challenges passively and never attempts to solve or bypass them.
 */

import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
import { chromium } from "playwright";

let browser = null;
let context = null;
let page = null;

const CAPTCHA_SELECTORS = [
  'iframe[src*="recaptcha"]',
  'iframe[src*="hcaptcha"]',
  'iframe[src*="challenges.cloudflare.com"]',
  'iframe[src*="turnstile"]',
  ".g-recaptcha",
  ".h-captcha",
  "[data-sitekey]",
  "altcha-widget",
];

async function detectCaptcha(targetPage) {
  for (const sel of CAPTCHA_SELECTORS) {
    const count = await targetPage.locator(sel).count();
    if (count > 0) return true;
  }
  const bodyText = await targetPage
    .evaluate(() => (document.body?.innerText || "").toLowerCase())
    .catch(() => "");
  return (
    bodyText.includes("verify you are human") ||
    bodyText.includes("complete the security check")
  );
}

async function extractSnapshot(targetPage) {
  return await targetPage.evaluate(() => {
    const clean = (s) => (s || "").replace(/\s+/g, " ").trim();
    const labelFor = (el) => {
      if (el.id) {
        const lbl = document.querySelector(`label[for="${CSS.escape(el.id)}"]`);
        if (lbl) return clean(lbl.innerText);
      }
      const parentLabel = el.closest("label");
      if (parentLabel) return clean(parentLabel.innerText);
      const aria = el.getAttribute("aria-label") || el.getAttribute("placeholder");
      if (aria) return clean(aria);
      const container = el.closest(".field, .application-question, [data-testid]");
      if (container) {
        const heading = container.querySelector("label, .label, legend, p, span");
        if (heading) return clean(heading.innerText);
      }
      return clean(el.name || el.id || "Unknown question");
    };

    const buildSelector = (el, idx) => {
      if (el.id) return `#${CSS.escape(el.id)}`;
      if (el.name) return `${el.tagName.toLowerCase()}[name="${el.name.replace(/"/g, '\\"')}"]`;
      el.setAttribute("data-gh-idx", String(idx));
      return `[data-gh-idx="${idx}"]`;
    };

    const inputs = Array.from(document.querySelectorAll("input, textarea, select"));
    const fields = [];
    inputs.forEach((el, idx) => {
      const style = window.getComputedStyle(el);
      const inputType = (el.getAttribute("type") || el.tagName.toLowerCase()).toLowerCase();
      if (inputType === "hidden" || inputType === "submit" || style.display === "none") {
        return;
      }
      const options =
        el.tagName.toLowerCase() === "select"
          ? Array.from(el.options).map((o) => clean(o.text || o.value))
          : [];
      fields.push({
        selector: buildSelector(el, idx),
        label: labelFor(el),
        name: el.getAttribute("name") || null,
        field_type: inputType,
        required: el.hasAttribute("required") || el.getAttribute("aria-required") === "true",
        options,
        current_value: el.value ? String(el.value) : null,
      });
    });

    const submitBtn =
      document.querySelector('button[type="submit"], input[type="submit"], #submit_app, .postings-btn-submit');
    let submit_selector = null;
    if (submitBtn) {
      submit_selector = submitBtn.id
        ? `#${CSS.escape(submitBtn.id)}`
        : 'button[type="submit"], input[type="submit"]';
    }

    return {
      url: window.location.href,
      title: document.title || "",
      fields,
      submit_selector,
    };
  });
}

async function ensureBrowser(headless = true) {
  if (!browser) {
    const executablePath = process.env.GET_HIRED_CHROME_PATH || undefined;
    browser = await chromium.launch({
      headless,
      executablePath,
      args: ["--no-sandbox", "--disable-dev-shm-usage"],
    });
    context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    page = await context.newPage();
  }
  return page;
}

async function saveScreenshot(targetPage, screenshotDir, appId, suffix = "") {
  fs.mkdirSync(screenshotDir, { recursive: true });
  const filename = `${appId}${suffix}.png`;
  const outPath = path.join(screenshotDir, filename);
  await targetPage.screenshot({ path: outPath, fullPage: true });
  return outPath;
}

async function handleCommand(cmd) {
  switch (cmd.op) {
    case "open": {
      const p = await ensureBrowser(cmd.headless !== false);
      await p.goto(cmd.url, { waitUntil: "domcontentloaded", timeout: 30000 });
      await p.waitForTimeout(1000);
      const captcha_detected = await detectCaptcha(p);
      const snap = await extractSnapshot(p);
      let screenshot_path = null;
      if (cmd.screenshot_dir && cmd.app_id) {
        screenshot_path = await saveScreenshot(p, cmd.screenshot_dir, cmd.app_id, "_open");
      }
      return { ok: true, ...snap, captcha_detected, screenshot_path };
    }
    case "fill": {
      if (!page) throw new Error("No active page; call open first");
      let filled_count = 0;
      const errors = [];
      for (const act of cmd.actions || []) {
        try {
          const loc = page.locator(act.selector).first();
          if (act.kind === "file") {
            await loc.setInputFiles(act.value);
          } else if (act.kind === "select") {
            await loc.selectOption({ label: act.value }).catch(() => loc.selectOption(act.value));
          } else if (act.kind === "checkbox") {
            if (act.value === "true" || act.value === "yes") await loc.check();
            else await loc.uncheck();
          } else {
            await loc.fill(String(act.value));
          }
          filled_count += 1;
        } catch (err) {
          errors.push(`${act.selector}: ${err.message}`);
        }
      }
      await page.waitForTimeout(500);
      const captcha_detected = await detectCaptcha(page);
      const screenshot_path =
        cmd.screenshot_dir && cmd.app_id
          ? await saveScreenshot(page, cmd.screenshot_dir, cmd.app_id)
          : null;
      return { ok: true, filled_count, captcha_detected, screenshot_path, errors };
    }
    case "submit": {
      if (!page) throw new Error("No active page; call open first");
      const captchaBefore = await detectCaptcha(page);
      if (captchaBefore) {
        const screenshot_path =
          cmd.screenshot_dir && cmd.app_id
            ? await saveScreenshot(page, cmd.screenshot_dir, cmd.app_id, "_captcha")
            : null;
        return {
          ok: true,
          submitted: false,
          captcha_detected: true,
          confirmation_text: null,
          screenshot_path,
        };
      }
      await page.locator(cmd.submit_selector).first().click({ timeout: 15000 });
      await page.waitForTimeout(2000);
      const captcha_detected = await detectCaptcha(page);
      const confirmation_text = await page
        .evaluate(() => (document.body?.innerText || "").slice(0, 400))
        .catch(() => null);
      const screenshot_path =
        cmd.screenshot_dir && cmd.app_id
          ? await saveScreenshot(page, cmd.screenshot_dir, cmd.app_id, "_submitted")
          : null;
      return {
        ok: true,
        submitted: !captcha_detected,
        captcha_detected,
        confirmation_text,
        screenshot_path,
      };
    }
    case "close": {
      if (browser) {
        await browser.close();
        browser = null;
        context = null;
        page = null;
      }
      return { ok: true, shouldExit: true };
    }
    default:
      throw new Error(`Unknown op: ${cmd.op}`);
  }
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", async (line) => {
  const trimmed = line.trim();
  if (!trimmed) return;
  try {
    const cmd = JSON.parse(trimmed);
    const res = await handleCommand(cmd);
    const shouldExit = Boolean(res?.shouldExit);
    if (shouldExit) delete res.shouldExit;
    process.stdout.write(JSON.stringify(res) + "\n");
    if (shouldExit) {
      rl.close();
    }
  } catch (err) {
    process.stdout.write(JSON.stringify({ ok: false, error: err.message }) + "\n");
  }
});
