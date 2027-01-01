#!/usr/bin/env node
/** Isolated, durable, approval-bound ATS browser sessions. JSON-lines in/out. */
import fs from "node:fs";
import path from "node:path";
import crypto from "node:crypto";
import readline from "node:readline";
import { chromium } from "playwright";

let browser = null;
let active = null;
const CAPTCHA_SELECTORS = ['iframe[src*="recaptcha"]', 'iframe[src*="hcaptcha"]',
  'iframe[src*="challenges.cloudflare.com"]', 'iframe[src*="turnstile"]',
  '.g-recaptcha', '.h-captcha', '[data-sitekey]', 'altcha-widget'];
const hash = value => crypto.createHash('sha256').update(JSON.stringify(value)).digest('hex');

function sessionFile(cmd) {
  if (!/^[a-zA-Z0-9_-]{1,128}$/.test(cmd.app_id || '')) throw new Error('Invalid application ID');
  if (!cmd.screenshot_dir) throw new Error('Application artifacts directory is required');
  const dir = path.resolve(cmd.screenshot_dir, 'sessions');
  fs.mkdirSync(dir, {recursive: true, mode: 0o700});
  return path.join(dir, `${cmd.app_id}.json`);
}
function load(cmd) {
  const file = sessionFile(cmd);
  return fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : null;
}
function save(cmd, state) {
  const file = sessionFile(cmd);
  const temp = `${file}.tmp`;
  const descriptor = fs.openSync(temp,'w',0o600);
  try {fs.writeFileSync(descriptor,JSON.stringify(state));fs.fsyncSync(descriptor);} finally {fs.closeSync(descriptor);}
  fs.renameSync(temp, file);
  // Node cannot open/fsync directory handles on Windows. The file is still
  // flushed before the atomic rename; fsync the parent on platforms that support it.
  if (process.platform !== 'win32') {
    const directory = fs.openSync(path.dirname(file),'r');
    try {fs.fsyncSync(directory);} finally {fs.closeSync(directory);}
  }
}
async function detectCaptcha(p) {
  for (const sel of CAPTCHA_SELECTORS) {
    if (await p.locator(sel).count()) return true;
  }
  const text = await p.locator('body').innerText().catch(() => '');
  return /verify you are human|complete the security check/i.test(text);
}
async function snapshot(p) {
  return p.evaluate(() => {
    const clean = text => (text || '').replace(/\s+/g, ' ').trim();
    const fields = [];
    document.querySelectorAll('input,textarea,select').forEach((el, idx) => {
      const type = (el.getAttribute('type') || el.tagName).toLowerCase();
      const style = getComputedStyle(el);
      if (['hidden','submit','button','reset'].includes(type) || el.disabled ||
          (type !== 'file' && (style.display === 'none' || style.visibility === 'hidden'))) return;
      // A unique deterministic selector also disambiguates radio buttons with the same name.
      let selector;
      if (el.id && document.querySelectorAll(`#${CSS.escape(el.id)}`).length === 1) selector = `#${CSS.escape(el.id)}`;
      else {
        el.setAttribute('data-get-hired-field', String(idx));
        selector = `[data-get-hired-field="${idx}"]`;
      }
      const ownLabel = el.labels?.length ? Array.from(el.labels).map(l => clean(l.innerText)).join(' ') :
        clean(el.getAttribute('aria-label') || el.getAttribute('placeholder') ||
          el.closest('.field,.application-question,fieldset')?.querySelector('label,legend,.label')?.innerText || el.name || el.id);
      const groupLabel = ['radio','checkbox'].includes(type) ? clean(el.closest('fieldset')?.querySelector('legend')?.innerText) : '';
      const label = [groupLabel,ownLabel].filter(Boolean).join(' ');
      fields.push({selector, label, name: el.name || null, field_type: type,
        required: el.required || el.getAttribute('aria-required') === 'true' || /\*\s*$/.test(label),
        options: el.options ? Array.from(el.options).map(o => clean(o.text || o.value)) : type === 'radio' ? [el.value,ownLabel].filter(Boolean) : [],
        current_value: ['checkbox','radio'].includes(type) ? String(el.checked) :
          type === 'file' ? Array.from(el.files || []).map(f => f.name).join(',') : el.value || null});
    });
    const submit = document.querySelector('button[data-ui="application-form-submit"]')
      || document.querySelector('button[type="submit"],input[type="submit"],#submit_app,.postings-btn-submit');
    const submit_selector = !submit ? null
      : submit.id ? `#${CSS.escape(submit.id)}`
      : submit.getAttribute('data-ui') === 'application-form-submit' ? 'button[data-ui="application-form-submit"]'
      : 'button[type="submit"],input[type="submit"],.postings-btn-submit';
    return {url: location.href, title: document.title, fields, submit_selector};
  });
}
function fingerprint(snap) {
  return hash({url: snap.url, submit_selector:snap.submit_selector, fields: snap.fields.map(f => ({...f, current_value: f.current_value || null}))});
}
async function shot(p, cmd, suffix = '') {
  const dir = path.resolve(cmd.screenshot_dir);
  fs.mkdirSync(dir, {recursive: true, mode: 0o700});
  const file = path.join(dir, `${cmd.app_id}${suffix}.png`);
  await p.screenshot({path:file, fullPage:true});
  return file;
}
async function getBrowser(headless) {
  if (!browser) browser = await chromium.launch({headless: headless !== false,
    executablePath: process.env.GET_HIRED_CHROME_PATH || undefined,
    args:['--disable-dev-shm-usage']});
  return browser;
}
async function openSession(cmd, state) {
  if (active?.key === sessionFile(cmd) && !active.page.isClosed()) return active;
  if (active) await active.context.close();
  const b = await getBrowser(cmd.headless ?? state?.headless);
  const context = await b.newContext({viewport:{width:1280,height:900}, storageState:state?.storage_state});
  const page = await context.newPage();
  active = {key:sessionFile(cmd), context, page};
  await page.goto(state?.url || cmd.url, {waitUntil:'domcontentloaded',timeout:30000});
  // ATS frameworks can render forms after DOMContentLoaded.
  await page.locator('input,textarea,select,iframe').first().waitFor({timeout:10000}).catch(() => {});
  await page.waitForTimeout(500);
  if (state?.actions?.length) {
    await snapshot(page); // Restore deterministic selectors for unnamed fields.
    const errors = await applyActions(page, state.actions);
    if (errors.length) throw new Error(`Unable to restore reviewed application: ${errors.join('; ')}`);
  }
  return active;
}
async function applyActions(p, actions) {
  const errors = [];
  for (const act of actions) {
    try {
      const loc = p.locator(act.selector);
      if (await loc.count() !== 1) throw new Error('selector must identify exactly one field');
      if (act.kind === 'file') await loc.setInputFiles(act.value);
      else if (act.kind === 'select') await loc.selectOption({label:act.value}).catch(() => loc.selectOption(act.value));
      else if (act.kind === 'radio') {
        if (['true','yes','on'].includes(String(act.value).toLowerCase())) await loc.check();
        else if (await loc.inputValue() === String(act.value)) await loc.check();
        else throw new Error('radio answer must identify this option');
      } else if (act.kind === 'checkbox') await loc.setChecked(['true','yes','on'].includes(String(act.value).toLowerCase()));
      else await loc.fill(String(act.value));
    } catch (e) {errors.push(`${act.selector}: ${e.message}`);}
  }
  return errors;
}
async function validationErrors(p) {
  return p.evaluate(() => {
    const errors = [];
    for (const el of document.querySelectorAll('input,textarea,select,[aria-required="true"]')) {
      if (el.disabled) continue;
      const label = el.getAttribute('aria-label') || el.name || el.id || 'Field';
      if (el.willValidate && !el.checkValidity()) errors.push(`${label}: ${el.validationMessage || 'invalid or missing required value'}`);
      else if (el.getAttribute('aria-required') === 'true') {
        if (!['INPUT','TEXTAREA','SELECT'].includes(el.tagName)) {
          if (!el.querySelector('input,textarea,select')) errors.push(`${label}: unsupported required custom control; manual completion required`);
        } else {
          const missing = el.type === 'radio' && el.name ? !Array.from(el.form?.elements || document.querySelectorAll('input[type=radio]')).some(other => other.type === 'radio' && other.name === el.name && other.checked) : el.type === 'checkbox' || el.type === 'radio' ? !el.checked : !String(el.value || '').trim();
          if (missing) errors.push(`${label}: missing required value`);
        }
      }
    }
    return errors;
  });
}

function snapshotRequiredErrors(snap) {
  return snap.fields.filter(field => {
    if (!field.required) return false;
    if (field.field_type === 'radio' && field.name) return !snap.fields.some(other => other.field_type === 'radio' && other.name === field.name && other.current_value === 'true');
    return field.field_type === 'checkbox' || field.field_type === 'radio' ? field.current_value !== 'true' : !String(field.current_value || '').trim();
  }).map(field => `${field.label || field.name || 'Field'}: missing required value`);
}

async function handle(cmd) {
  switch (cmd.op) {
    case 'open': {
      const state = load(cmd);
      if (state?.submit_intent || state?.receipt) throw new Error('This application has a submission record; inspect its receipt before preparing another attempt');
      // Explicit preparation refreshes the form; approval restoration uses the saved state instead.
      if (active) {await active.context.close(); active = null;}
      const {page,context} = await openSession(cmd, null);
      const snap = await snapshot(page);
      save(cmd,{url:snap.url,headless:cmd.headless !== false,actions:[],storage_state:await context.storageState()});
      return {ok:true,...snap,captcha_detected:await detectCaptcha(page),screenshot_path:await shot(page,cmd,'_open')};
    }
    case 'fill': {
      const state = load(cmd);
      if (!state || state.submit_intent || state.receipt) throw new Error('Application is not available for filling');
      const {page,context} = await openSession(cmd,state);
      await snapshot(page);
      const actions = cmd.actions || [];
      const errors = await applyActions(page,actions);
      const filled_count = actions.length - errors.length;
      await page.waitForTimeout(300);
      errors.push(...await validationErrors(page));
      const snap = await snapshot(page);
      errors.push(...snapshotRequiredErrors(snap));
      if (!snap.fields.length) errors.push('No supported application form fields were detected; manual completion required');
      if (!snap.submit_selector) errors.push('No supported Submit button was detected; complete preceding form steps manually');
      const captcha_detected = await detectCaptcha(page);
      const screenshot_path = await shot(page,cmd);
      const review_token = errors.length || captcha_detected ? null : hash({application:cmd.app_id,form:fingerprint(snap),actions});
      save(cmd,{...state,url:snap.url,actions,storage_state:await context.storageState(),form_fingerprint:fingerprint(snap),review_token,submit_selector:snap.submit_selector,screenshot_path});
      return {ok:true,filled_count,
        captcha_detected,screenshot_path,errors,review_token};
    }
    case 'submit': {
      const state = load(cmd);
      if (!state?.review_token || state.review_token !== cmd.review_token) throw new Error('Approval does not match the reviewed form; prepare and review this application again');
      if (state.receipt) return {ok:true,...state.receipt};
      if (state.submit_intent) throw new Error('Previous submission has an uncertain outcome; inspect the ATS and audit receipt before retrying. Automatic duplicate submission is blocked.');
      const {page} = await openSession(cmd,state);
      if (await detectCaptcha(page)) return {ok:true,submitted:false,captcha_detected:true,confirmation_text:null,screenshot_path:await shot(page,cmd,'_captcha')};
      const errors = await validationErrors(page);
      if (errors.length) throw new Error(`Required/invalid fields: ${errors.join('; ')}`);
      const snap = await snapshot(page);
      const missing = snapshotRequiredErrors(snap);
      if (missing.length) throw new Error(`Required fields: ${missing.join('; ')}`);
      if (fingerprint(snap) !== state.form_fingerprint) throw new Error('The restored form or its values changed since review; prepare and approve the application again');
      const selector = cmd.submit_selector;
      if (!selector || selector !== state.submit_selector || await page.locator(selector).count() !== 1) throw new Error('Submit selector is missing or ambiguous');
      const beforeText = await page.locator('body').innerText().catch(() => '');
      if (/thank you for (applying|your application)|application (has been |was |is )?(successfully )?(submitted|received)/i.test(beforeText)) {
        throw new Error('A confirmation already appears on this page; inspect the ATS before submitting');
      }
      // Persist intent BEFORE clicking; a process crash cannot silently repeat an external action.
      const intent = {...state,submit_intent:new Date().toISOString()};
      save(cmd,intent);
      await page.locator(selector).click({timeout:15000});
      const successPattern = /thank you for (applying|your application)|application (has been |was |is )?(successfully )?(submitted|received)|we(?:'ve| have) received your application/i;
      await page.waitForFunction(pattern => new RegExp(pattern,'i').test(document.body?.innerText || ''),successPattern.source,{timeout:15000}).catch(() => {});
      const captcha_detected = await detectCaptcha(page);
      const text = await page.locator('body').innerText().catch(() => '');
      const validation = await validationErrors(page);
      const submitted = !captcha_detected && !validation.length && successPattern.test(text);
      const confirmation_text = submitted ? text.match(successPattern)?.[0] :
        `Submission is unconfirmed. ${validation.join('; ') || 'No recognized ATS confirmation was displayed.'}`;
      const receipt = {submitted,captcha_detected,confirmation_text,screenshot_path:await shot(page,cmd,submitted ? '_submitted' : '_unconfirmed'),url:page.url(),recorded_at:new Date().toISOString()};
      // Only confirmed receipts are replayable. Unconfirmed attempts retain intent to prevent duplicates.
      save(cmd,{...intent,receipt:submitted ? receipt : null,last_attempt:receipt});
      return {ok:true,...receipt};
    }
    case 'close': {
      if (browser) await browser.close();
      browser = null; active = null;
      return {ok:true,shouldExit:true};
    }
    default: throw new Error(`Unknown operation: ${cmd.op}`);
  }
}

// A daemon and an interactive CLI may operate concurrently. Reserve each application
// across processes so neither can click after both have read the same pre-submit state.
async function lockedHandle(cmd) {
  if (cmd.op === 'close') return handle(cmd);
  const lock = `${sessionFile(cmd)}.lock`;
  if (fs.existsSync(lock)) {
    let owner;
    try {owner = Number(fs.readFileSync(path.join(lock,'pid'),'utf8'));} catch {}
    if (owner) {
      let alive = true;
      try {process.kill(owner,0);} catch (error) {if (error.code === 'ESRCH') alive = false;}
      if (!alive) fs.rmSync(lock,{recursive:true,force:true});
    } else if (Date.now() - fs.statSync(lock).mtimeMs > 120000) fs.rmSync(lock,{recursive:true,force:true});
  }
  try {fs.mkdirSync(lock,{mode:0o700});} catch {throw new Error('Application session is busy in another process; retry after it finishes');}
  fs.writeFileSync(path.join(lock,'pid'),String(process.pid),{mode:0o600});
  try {return await handle(cmd);} finally {fs.rmSync(lock,{recursive:true,force:true});}
}

const rl = readline.createInterface({input:process.stdin,crlfDelay:Infinity});
let queue = Promise.resolve();
rl.on('line', line => {
  if (!line.trim()) return;
  queue = queue.then(async () => {
    try {
      const result = await lockedHandle(JSON.parse(line));
      const exit = result.shouldExit; delete result.shouldExit;
      process.stdout.write(JSON.stringify(result)+'\n');
      if (exit) rl.close();
    } catch (error) {process.stdout.write(JSON.stringify({ok:false,error:error.message})+'\n');}
  });
});
rl.on('close', () => {queue.finally(async () => {if (browser) await browser.close();});});
