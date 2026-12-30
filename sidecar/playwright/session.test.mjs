/** Local browser integration test. GET_HIRED_CHROME_PATH can select system Chromium. */
import test from 'node:test';
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createServer} from 'node:http';
import readline from 'node:readline';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

function sidecar() {
  const child = spawn(process.execPath,[fileURLToPath(new URL('./index.mjs',import.meta.url))],{
    env:process.env,stdio:['pipe','pipe','inherit']});
  const responses = [], waiting = [];
  readline.createInterface({input:child.stdout}).on('line',line => {
    const value = JSON.parse(line);
    if (waiting.length) waiting.shift()(value); else responses.push(value);
  });
  return {child, async call(command) {
    child.stdin.write(JSON.stringify(command)+'\n');
    if (responses.length) return responses.shift();
    return new Promise((resolve,reject) => {
      waiting.push(resolve);
      const timer = setTimeout(() => reject(new Error('Sidecar command timed out')),45000);
      timer.unref();
    });
  }, async close() {await this.call({op:'close'});}};
}

test('isolates reviewed sessions, restores after restart, validates and requires receipts', {timeout:120000}, async () => {
  let submissions = 0;
  let drift = false;
  let unconfirmedAttempts = 0;
  const server = createServer((req,res) => {
    res.setHeader('Content-Type','text/html');
    if (req.url.startsWith('/unconfirmed')) {unconfirmedAttempts++;res.end('<h1>Please contact the hiring team.</h1>');return;}
    if (req.url.startsWith('/submitted')) {submissions++;res.end('<h1>Thank you for applying!</h1>');return;}
    const extra = req.url.includes('drift') && drift ? '<input id="extra" required>' : '';
    const widgets = req.url.includes('widgets') ? '<fieldset><legend>Work authorization</legend><label for="yes">Yes</label><input id="yes" type="radio" name="auth" value="yes" required><label for="no">No</label><input id="no" type="radio" name="auth" value="no" required></fieldset><label for="consent">Email consent</label><input id="consent" type="checkbox" required><label for="visa">Visa sponsorship</label><select id="visa" required><option value="">Choose</option><option>No</option></select><label for="resume">Resume</label><input type="file" id="resume" style="display:none" required>' : '';
    const action = req.url.includes('no-confirm') ? '/unconfirmed' : '/submitted';
    res.end(`<form action="${action}"><label for="name">Name</label><input id="name" required>${extra}${widgets}<button type="submit">Submit</button></form>`);
  });
  await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
  const url = `http://127.0.0.1:${server.address().port}/form`;
  const directory = fs.mkdtempSync(path.join(os.tmpdir(),'get-hired-browser-'));
  let client = sidecar();
  const common = {screenshot_dir:directory,headless:true};
  try {
    for (const [app_id,name] of [['first','Ada'],['second','Grace']]) {
      const opened = await client.call({...common,op:'open',url,app_id});
      assert.equal(opened.ok,true,opened.error);
      const filled = await client.call({...common,op:'fill',app_id,actions:[{selector:'#name',kind:'text',value:name}]});
      assert.equal(filled.ok,true,filled.error);
      assert.deepEqual(filled.errors,[]);
      assert.ok(filled.review_token);
    }
    await client.call({...common,op:'open',app_id:'drift',url:url+'/drift'});
    const driftFill = await client.call({...common,op:'fill',app_id:'drift',actions:[{selector:'#name',kind:'text',value:'Alan'}]});
    assert.ok(driftFill.review_token);
    const widgets = await client.call({...common,op:'open',app_id:'widgets',url:url+'?widgets'});
    assert.ok(widgets.fields.some(f => f.selector === '#resume'),'Hidden file inputs must be usable');
    assert.ok(widgets.fields.some(f => f.selector === '#yes' && f.label === 'Work authorization Yes'));
    const resume = path.join(directory,'resume.txt');fs.writeFileSync(resume,'Candidate resume');
    const widgetsFill = await client.call({...common,op:'fill',app_id:'widgets',actions:[
      {selector:'#name',kind:'text',value:'Ada'}, {selector:'#yes',kind:'radio',value:'true'},
      {selector:'#consent',kind:'checkbox',value:'true'},{selector:'#visa',kind:'select',value:'No'},
      {selector:'#resume',kind:'file',value:resume},
    ]});
    assert.deepEqual(widgetsFill.errors,[]);
    assert.ok(widgetsFill.review_token);
    const lock = path.join(directory,'sessions/first.json.lock');
    fs.mkdirSync(lock);fs.writeFileSync(path.join(lock,'pid'),String(process.pid));
    const busy = await client.call({...common,op:'fill',app_id:'first',actions:[]});
    assert.equal(busy.ok,false);assert.match(busy.error,/busy in another process/);
    fs.rmSync(lock,{recursive:true});
    const first = JSON.parse(fs.readFileSync(path.join(directory,'sessions/first.json')));
    const second = JSON.parse(fs.readFileSync(path.join(directory,'sessions/second.json')));
    assert.notEqual(first.review_token,second.review_token);
    const wrong = await client.call({...common,op:'submit',app_id:'first',review_token:second.review_token,submit_selector:'button[type="submit"],input[type="submit"],.postings-btn-submit'});
    assert.equal(wrong.ok,false);
    assert.match(wrong.error,/Approval does not match/);
    assert.equal(submissions,0);
    await client.close();
    client = sidecar();
    drift = true;
    const drifted = await client.call({...common,op:'submit',app_id:'drift',review_token:driftFill.review_token,submit_selector:'button[type="submit"],input[type="submit"],.postings-btn-submit'});
    assert.equal(drifted.ok,false);
    assert.match(drifted.error,/Required\/invalid fields|form or its values changed/);
    assert.equal(submissions,0);
    const submitted = await client.call({...common,op:'submit',app_id:'first',review_token:first.review_token,submit_selector:'button[type="submit"],input[type="submit"],.postings-btn-submit'});
    assert.equal(submitted.ok,true,submitted.error);
    assert.equal(submitted.submitted,true,submitted.confirmation_text);
    assert.equal(submissions,1);
    const replay = await client.call({...common,op:'submit',app_id:'first',review_token:first.review_token,submit_selector:'button[type="submit"],input[type="submit"],.postings-btn-submit'});
    assert.equal(replay.submitted,true);
    assert.equal(submissions,1,'Receipt replay must never send again');
    const opened = await client.call({...common,op:'open',app_id:'incomplete',url});
    assert.equal(opened.ok,true,opened.error);
    const invalid = await client.call({...common,op:'fill',app_id:'incomplete',actions:[]});
    assert.equal(invalid.review_token,null);
    assert.match(invalid.errors.join(' '),/Name|name/);
    const blocked = await client.call({...common,op:'submit',app_id:'incomplete',review_token:null,submit_selector:'button[type="submit"],input[type="submit"],.postings-btn-submit'});
    assert.equal(blocked.ok,false);
    assert.equal(submissions,1);
    // Simulate a crash after the intent was committed but before a receipt was observed.
    second.submit_intent = new Date().toISOString();
    fs.writeFileSync(path.join(directory,'sessions/second.json'),JSON.stringify(second));
    const uncertain = await client.call({...common,op:'submit',app_id:'second',review_token:second.review_token,submit_selector:'button[type="submit"],input[type="submit"],.postings-btn-submit'});
    assert.equal(uncertain.ok,false);
    assert.match(uncertain.error,/uncertain outcome/);
    assert.equal(submissions,1);
    await client.call({...common,op:'open',app_id:'unknown',url:url+'?no-confirm'});
    const unknownFill = await client.call({...common,op:'fill',app_id:'unknown',actions:[{selector:'#name',kind:'text',value:'Ada'}]});
    const unknown = await client.call({...common,op:'submit',app_id:'unknown',review_token:unknownFill.review_token,submit_selector:'button[type="submit"],input[type="submit"],.postings-btn-submit'});
    assert.equal(unknown.ok,true,unknown.error);
    assert.equal(unknown.submitted,false,'A click without confirmation must not count as submitted');
    assert.equal(unconfirmedAttempts,1);
    const unknownAgain = await client.call({...common,op:'submit',app_id:'unknown',review_token:unknownFill.review_token,submit_selector:'button[type="submit"],input[type="submit"],.postings-btn-submit'});
    assert.equal(unknownAgain.ok,false);assert.match(unknownAgain.error,/uncertain outcome/);
    assert.equal(unconfirmedAttempts,1);
  } finally {
    await client.close().catch(() => client.child.kill());
    server.close();
    fs.rmSync(directory,{recursive:true,force:true});
  }
});

test('prepares and submits a Workable-style form across sidecar restart', {timeout:120000}, async () => {
  let submissions = 0;
  const server = createServer((req,res) => {
    res.setHeader('Content-Type','text/html');
    if (req.url.startsWith('/submitted')) {submissions++;res.end('<h1>Thank you for applying!</h1>');return;}
    res.end('<form action="/submitted"><label for="fn">First name</label><input id="fn" name="firstname" required><label for="ln">Last name</label><input id="ln" name="lastname" required><label for="em">Email</label><input id="em" name="email" type="email" required><button type="submit" data-ui="application-form-submit">Submit application</button></form>');
  });
  await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
  const url = `http://127.0.0.1:${server.address().port}/acme/j/SC01/apply`;
  const directory = fs.mkdtempSync(path.join(os.tmpdir(),'get-hired-workable-'));
  let client = sidecar();
  const common = {screenshot_dir:directory,headless:true};
  try {
    const opened = await client.call({...common,op:'open',url,app_id:'workable-1'});
    assert.equal(opened.ok,true,opened.error);
    assert.equal(opened.submit_selector,'button[data-ui="application-form-submit"]');
    const filled = await client.call({...common,op:'fill',app_id:'workable-1',actions:[
      {selector:'#fn',kind:'text',value:'Ada'},
      {selector:'#ln',kind:'text',value:'Lovelace'},
      {selector:'#em',kind:'text',value:'ada@example.com'},
    ]});
    assert.equal(filled.ok,true,filled.error);
    assert.deepEqual(filled.errors,[]);
    assert.ok(filled.review_token);
    await client.close();
    client = sidecar();
    const submitted = await client.call({...common,op:'submit',app_id:'workable-1',review_token:filled.review_token,submit_selector:opened.submit_selector});
    assert.equal(submitted.ok,true,submitted.error);
    assert.equal(submitted.submitted,true,submitted.confirmation_text);
    assert.equal(submissions,1);
    const replay = await client.call({...common,op:'submit',app_id:'workable-1',review_token:filled.review_token,submit_selector:opened.submit_selector});
    assert.equal(replay.submitted,true);
    assert.equal(submissions,1,'Workable receipt replay must not submit twice');
  } finally {
    await client.close().catch(() => client.child.kill());
    server.close();
    fs.rmSync(directory,{recursive:true,force:true});
  }
});

test('prioritizes Workable submit button over earlier submit buttons in multi-form DOM', {timeout:120000}, async () => {
  let otherSubmissions = 0;
  let appSubmissions = 0;
  const server = createServer((req,res) => {
    res.setHeader('Content-Type','text/html');
    if (req.url.startsWith('/search')) {otherSubmissions++;res.end('<h1>Search results</h1>');return;}
    if (req.url.startsWith('/submitted')) {appSubmissions++;res.end('<h1>Thank you for applying!</h1>');return;}
    res.end(
      '<form action="/search"><label for="q">Search</label><input id="q" name="q" type="search"><button id="search-submit" type="submit">Search</button></form>'
      + '<form action="/submitted"><label for="fn">First name</label><input id="fn" name="firstname" required><label for="ln">Last name</label><input id="ln" name="lastname" required><label for="em">Email</label><input id="em" name="email" type="email" required><button type="submit" data-ui="application-form-submit">Submit application</button></form>'
    );
  });
  await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
  const url = `http://127.0.0.1:${server.address().port}/acme/j/SC02/apply`;
  const directory = fs.mkdtempSync(path.join(os.tmpdir(),'get-hired-workable-multi-'));
  const client = sidecar();
  const common = {screenshot_dir:directory,headless:true};
  try {
    const opened = await client.call({...common,op:'open',url,app_id:'workable-multi'});
    assert.equal(opened.ok,true,opened.error);
    assert.equal(opened.submit_selector,'button[data-ui="application-form-submit"]');
    const filled = await client.call({...common,op:'fill',app_id:'workable-multi',actions:[
      {selector:'#fn',kind:'text',value:'Ada'},
      {selector:'#ln',kind:'text',value:'Lovelace'},
      {selector:'#em',kind:'text',value:'ada@example.com'},
    ]});
    assert.equal(filled.ok,true,filled.error);
    assert.deepEqual(filled.errors,[]);
    assert.ok(filled.review_token);
    const submitted = await client.call({...common,op:'submit',app_id:'workable-multi',review_token:filled.review_token,submit_selector:opened.submit_selector});
    assert.equal(submitted.ok,true,submitted.error);
    assert.equal(submitted.submitted,true,submitted.confirmation_text);
    assert.equal(otherSubmissions,0,'Earlier generic submit button must not be clicked');
    assert.equal(appSubmissions,1,'Workable application form must be submitted');
  } finally {
    await client.close().catch(() => client.child.kill());
    server.close();
    fs.rmSync(directory,{recursive:true,force:true});
  }
});
