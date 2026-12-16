# Get Hired | Landing page redesign
Implementation brief for Sol · 16 December 2026 · Planning only

## 01 / Make the agent’s work inspectable

**The first interaction should answer a question a job seeker would actually ask.** Why did this role make my shortlist, and where did that sentence in my email come from?

### The proposed experience

Open on a warm, light page. On the left, say what runs, where it runs and who approves it. On the right, give the visitor one sample job. Let them inspect a claim, trace it to a résumé bullet and see the draft waiting for review. Carry that same material into the recorded terminal session. Make the install command available immediately.

The distinguishing visual is a thin green line from a sentence to its source. It borrows the direction of the supplied arrow. It has a job to do whenever it appears. Drop the full-screen wipe, giant isolated slogan, duplicate feature grids and decorative empty scroll distance.

### Who should get what

- **Job seeker.** Within one screen, understand what the agent prepares and what requires approval. Within two clicks, find proof for a claim without uploading a résumé.
- **Terminal user.** Copy a working command, check compatibility, start with sample data and learn how to keep the worker running.
- **Privacy-conscious evaluator.** Locate the differences between local storage, provider calls, browser activity and delivery before connecting accounts.
- **Contributor.** Reach a real Rust example, understand how plugins are registered and find the contribution rules without installing anything.

### How to use this brief

Sections 02–04 set the direction. Sections 05–10 supply the replacement page copy. Quoted blocks are visitor-facing. Other text specifies placement, behavior and checks. Sections 11–12 define quality. Sections 13–14 are independent release decisions. Sections 15–16 give build order and sign-off.

**Scope.** Sol can build the page with verified current labels while the maintainer handles distribution and licensing separately. This plan authorizes no publication, tag change, relicensing or dependency change.

## 02 / What to borrow from launch sites

### One visual idea with a practical purpose

Shopify’s *The Renaissance Edition* won the [2026 Webby for Best Home Page](https://winners.webbyawards.com/winners/websites-and-mobile-sites/features-design/best-home-page). Its [design case study](https://rgd.ca/hiring-designers/award-winners/2026-in-house-award-winners/the-renaissance-edition) describes a coherent art direction across a large release. Here, make the connection between a claim and its source the visual idea. Use it in the sample, the explanation of approvals and the footer’s return path. Spend no bytes on a 3D scene.

### Let people investigate before they commit

[Vercel’s product tour retrospective](https://vercel.com/blog/designing-the-vercel-virtual-product-tour) explains self-paced exploration and why shrinking a desktop experience failed on mobile. Give visitors three selectable views of the same job. On phones, stack the claim and evidence in reading order. Keep the terminal recording available as a second, literal view of the software.

### Tell people exactly what an agent can do

[Claude Code](https://claude.com/product/claude-code) pairs tasks with permissions and review. [OpenCode](https://opencode.ai/) makes installation, model choice and source easy to find. Apply both lessons. Put the approval boundary in the first paragraph, the copy control beside the command and the source link in the main navigation. Treat privacy and provider cost as buying questions even for open-source software.

### Control the visual noise

[Linear’s interface redesign](https://linear.app/now/how-we-redesigned-the-linear-ui) emphasizes alignment and hierarchy. Use one sheet for the sample, a stable label column for operating details and one conspicuous action in the header. Avoid fake browser controls, fabricated usage numbers, client logos and invented quotes.

### Prototype the smallest motion first

[Jitter’s engineering account on Codrops](https://tympanus.net/codrops/2025/09/02/a-behind-the-scenes-look-at-the-new-jitter-website/) describes using CSS for responsive effects. Test the claim-to-source transition at phone width first. If the transition makes reading slower, keep the connection visible and remove the movement.

## 03 / Page map and layout

**Keep the scroll continuous.** Give fast installers, cautious evaluators and contributors direct routes. Anchor links must work on first load, back navigation and refresh.

### Desktop · 1440 × 900 reference

```text
  mark      Demo    How it works    Plugins    FAQ    Pause    GitHub    Install
  __________________________________________________________________________

  Open-source job search agent            | Emerald halftone field            |
  Your job search runs                    |   Sample job    PulseStream       |
  in the background.                      |   Match    Evidence    Draft      |
  Product, schedule and approval          |   Role + fit + specific reason    |
  [ npm install -g get-hired      Copy ]  |   Source excerpt                  |
  Requirements    Watch the 24s demo      |   [View evidence]                 |
                                          |___________________________________|

  Inside the terminal                     [ Recorded session and chapters   ]
```

Use the release-appropriate command from section 13 throughout. At 1280 × 720 aim to show the full heading, approval copy, command and first sample action. At 900px high let the next section start to appear. Keep natural height when text scales.

### Phone · 390 × 844 reference

```text
  mark         Pause   Install    Menu
  Open-source job search agent
  Heading and short explanation
  [ Full command                Copy ]
  Requirements · Watch the 24s demo
  Sample job · PulseStream
  [ Match ] [ Evidence ] [ Draft ]
  Why the role fits / next action
  Inside the terminal
```

Keep the title and command visible early. Let the sample continue below the fold. The recording gets its own full-width frame, a readable chapter summary and transcript.

### Route order

`#home` sample → `#demo` recording → `#workflow` autonomy and data → `#install` setup → `#plugins` community → `#faq` questions → footer. Keep `#main`, `#transcript` and the existing `#details` target on the data subsection. Use normal anchors for navigation. Visitors can take any route without completing the example.


## 04 / Art direction and brand system

### The page should feel like a carefully edited document

Use warm paper behind the main story, a luminous green field around the interactive sample and dark ink behind the real terminal and footer. The sample is the only floating sheet. Elsewhere use thin rules, aligned type and breathing room. Keep the install block compact and dark. Retire the full-height dark opening, rainbow glows, floating badges and generic icon tiles.

### Color roles

- **Page** `#F7F8F3` · sheet `#FFFFFF` · ink `#102C21` · secondary `#486156`. Ink and secondary on paper measure 14.0:1 and 6.3:1.
- **Action** `#057044` with white labels, 6.2:1. Use the same green for underlined links on paper, 5.8:1. Selected row tint `#E4F5E9`. Neutral dividers `#D9E3DB`, control borders `#688174` on white.
- **Brand** `#78D695` on pine `#11281D`, 8.8:1. Reserve mint for dark surfaces. Keep labels on opaque surfaces away from the moving glow. Pair state color with text and shape.

### Geometry and rhythm

Use the local DM Sans variable file. H1 60–72px/1.02, weight 620, tracking -0.045em. H2 40–48px/1.1. Body 18px/1.55. Labels 14–16px/1.4. Use system monospace for commands, timecodes and file names. Phone H1 38–46px, H2 30–34px, body 16–17px. Let headings wrap naturally.

Max width 1200px. Above 1023px use a 12-column grid with 24px gaps and a 6/6 hero. At 768–1023px stack the hero in a centered 720px column. Below 768px use 20px gutters, 16px at 360px and below. Section spacing 96/72/56px. Use 28px field, 20px sheet and 12px control radii.

### The supplied symbol

Reuse the two paths from `mark.svg` together and in proportion. Keep the dark tile for favicon and home. Use the standalone mark on dark surfaces. No bitmap wordmark or watermark. The line leading to a selected source borrows the arrow’s angle without deforming the logo.

## 05 / Navigation and the first interaction

### Copy · top bar and introduction

> Demo · How it works · Plugins · FAQ · Pause motion · GitHub · Install

> Open-source job search agent

> **Your job search runs in the background.**

> Get Hired runs on your machine. It checks job boards on a schedule, ranks roles against your résumé and drafts outreach. You approve each email or application before it goes out.

> `npm install -g get-hired`   Copy

> Windows x64 · Linux x64 · Requirements · Watch the 24s demo

Use section 13’s beta wording and pinned command until the stable release passes. Keep the command static here. Requirements and Install go to `#install`. Watch goes to `#demo` and requests playback. The Demo link only navigates. Use “Get Hired home” as the accessible name of the mark.

### Copy · persistent sample header

> Sample job · PulseStream · Remote

> **Senior Backend Engineer** · Rust / Distributed Cache

> Match · Evidence · Draft

### How to frame the example

Keep the sheet flat and opaque on the emerald field. Use a single header, then the view selector, then one example. No fake live status, loading dots or automatic tab rotation. The visitor picks the pace.

Lead with the role name. Place the score beside its plain-language reason. The deeper proof is the connection between a draft sentence and a real line from the sample résumé. Show the phrase in dark green on a pale green highlight, with a 1.5px line ending beside the source. Both labels must still explain the connection if the decoration disappears.

### Match · default view

> **85% profile match** · Hacker News

> PulseStream runs a real-time pipeline in Rust and PostgreSQL. Your profile lists both, plus experience leading a pipeline that processed 10 million events a day.

> The score measures fit with your profile. It can’t predict an interview.

> View evidence

### Evidence · selected claim and source

> **From the draft** · “cut p99 latency by 60%”

> **Résumé · TechCorp · Senior Software Engineer**

> “Reduced p99 latency by 60% through architectural redesign”

> Read draft

### Draft · a review state with no real action

> **Awaiting approval** · To Elena Vance, CTO

> **Rust pipeline scale at PulseStream**

> Hi Elena, I saw that PulseStream processes 10M+ events a day. At TechCorp, I led a real-time pipeline and cut p99 latency by 60%. What’s the biggest latency challenge your team is working on now?

> Check the 60% claim · Back to match

Keep “Sample job” visible. Label the shortened email “Example draft”. Check returns to Evidence. Avoid a working Send or Approve control. Sample sources are listed in section 15.

## 06 / Show the actual terminal

### Copy · recording and accessible description

> **Inside the terminal**

> Follow a search from the shortlist to an email waiting for review. This 24-second session uses a sample profile and simulated jobs in Get Hired 0.1.2.

> Play demo · Pause demo · Restart · Read transcript

Use native playback, seek, caption and fullscreen controls. Add a restart button, selectable chapter rail and a native transcript disclosure. Keep one set of playback controls. Use these lines for the transcript and chapter summaries. Split captions into short, timed phrases after checking frames.

- **00:00 · Console.** The offline console opens. The user types `/dashboard` to inspect the workspace.
- **00:06 · Queue.** The dashboard summarizes the sample search and pending work.
- **00:08.5 · Matches.** HyperionDB is selected. The list also shows PulseStream at 85% and RetailCorp at 22%.
- **00:13 · Draft.** An email to Elena at PulseStream awaits review. The draft cites a 60% reduction in p99 latency.
- **00:18.5 · Profile.** The candidate’s profile opens. Around 00:20.25 the view moves to supporting evidence.
- **00:23 · Console.** The recording returns to chat and loops.

### Media direction

Keep `demo.mp4`, `demo-poster.webp` and update `demo.vtt`. The 1200 × 656 muted H.264 file already zooms in on typing and review. Preserve its framing. Avoid a second CSS zoom, frame-by-frame scroll seeking or fake blinking pointers. Use a 16–20px corner radius and slim pine mat. Use nine columns for the player and three for chapters. Below 1024px put chapters underneath.

On phones place the current chapter summary below the player and offer a vertical chapter list. Make the summaries useful at ordinary text size even if no terminal pixels are readable. Never announce every time update to screen readers. If playback fails, show the poster, transcript and “Video unavailable. Read the walkthrough below.”

### Continuity check

The page sample follows PulseStream. The video briefly selects another role. Keep both labels accurate. Review frame changes at 6, 8.5, 13, 18.5, 20.25 and 23 seconds before shipping.


## 07 / Explain the work and its limits

### Copy · how it works

> **What happens between searches?**

> **On your schedule**

> Pick sources such as Hacker News, Y Combinator, company job boards or RSS feeds. The worker checks for openings, compares them with your profile and records why each role made the shortlist.

> **Before you send anything**

> Get Hired researches the company and drafts an email using your experience. Check the recipient, the wording and the evidence. Edit the draft and the new version needs your approval again.

> **For an application**

> With the browser tools configured, the agent can fill supported Greenhouse, Lever and Ashby forms. Missing required answers stop the process. Review the filled form and screenshot before you approve submission.

> **After an email**

> Connect Gmail to send approved messages and check replies. A reply cancels the planned follow-up. Each follow-up draft needs its own review. You send social messages yourself.

Use four text rows divided by fine rules. Keep left labels aligned, right copy to 58 characters per line on average. Stack each label over the text on mobile. Avoid another carousel. Align a small editorial rule beside the two approval rows.

### Copy · data and control

> **Where does my information go?**

> Your profile, evidence, decisions and delivery history live in a local workspace. Choose Ollama for local inference or connect a hosted model. Hosted providers receive the inputs needed for their tasks, which can include résumé text and project details.

> Checking live listings contacts job sites. Preparing a form can upload your résumé before you approve submission. If you connect Telegram, review cards and screenshots can reach that chat. Private GitHub monitoring is opt-in.

> Read the setup guide · See how approvals work

Keep the upload disclosure visible before setup. This subsection owns `#details`. Link to `docs/interactive-cli.md` and `CONTRIBUTING.md#approval-and-recovery-invariants`. No uploads, account prompts, provider keys or model calls on the site.

## 08 / Installation and the first useful result

### Copy · installation block

> **Run your first search**

> You’ll need Node.js 20 or newer with npm on Windows x64 or Linux x64. Linux also needs glibc and OpenSSL 3. The npm package includes the native program, so you can skip installing Rust.

> `npm install -g get-hired`   Copy

> **1. Open the console.** Run `get-hired` in your terminal. Use the arrow keys and Enter to choose the offline demo, a local Ollama model or a hosted provider.

> **2. Check your matches.** For a live search, add your profile and pick your sources. In the console, run `/search` and then `/dashboard`. Press Esc to return to chat.

> **3. Keep it running.** Set a schedule and choose True in `/remote` to keep the worker active when you close chat. Keep that computer awake and online. Use `/pause` and `/continue` in chat to stop and restart background work.

> View package on npm · Full setup guide

Apply section 13’s release condition here and in the hero. Distinguish shell commands from console commands with visible labels “Terminal” and “Inside Get Hired”. The copy button always copies only the install line. Do not add prompts, chained commands or OS download tiles.

### Copy · optional details disclosure

> **When do I need extra software?**

> For PDF résumés, install Poppler. DOCX import uses Python 3. For browser applications, set up the Playwright bridge and Chromium separately. You can start with search and email drafts while you leave browser support off.

> Browser setup instructions

Link to `docs/distribution.md`. Keep required platform details above the command. Use a dark rounded terminal strip, with the action always in reach. The animation in section 11 runs here only. On narrow screens put Copy on the next line if the longest full command would clip. No text shrinking to fit.

### Support boundary

Do not advertise macOS, ARM or musl npm binaries. Remove landing-page references to downloadable launchers, tarballs, pip and platform package names. Retain the source project’s separate distribution and contributor documentation.

## 09 / Make open source actionable

### Copy · contribution section

> **Add a job board you care about**

> Does your local tech community publish an RSS or Atom feed? Add it as a source in setup. If the board needs a custom integration, fork Get Hired and build a source in Rust.

> **How a plugin fits in**

> The Rust harness keeps the agent running, saves progress and checks approvals. A `Source` returns job listings. A read-only `Tool` adds research. A `Hook` can flag or block work. A `Channel` brings review requests to another interface.

> Register your extension in the code and rebuild your fork. Run `get-hired plugins` to inspect registered sources, tools and hooks.

> **Start with a source**

> Use the RSS adapter as an example. Give each job a stable ID and a link back to its publisher. Test with a saved listing, then fetch it twice to check that it appears only once. Share your changes in a pull request.

> Read the contributor guide · Open the RSS example · Browse the plugin API

### Design and interaction

Give this a quiet, two-column editorial layout. Put the question, the four extension types and the steps to contribute on the left. On the right show a compact file index with each real file as a link and a one-line purpose. At tablet width stack it in reading order. Do not include a fake package gallery, install counters or “Install plugin” buttons.

- **Source contract** · `crates/plugin-api/src/lib.rs` · “See what the harness expects.”
- **RSS example** · `crates/sources/src/rss.rs` · “Follow a listing from feed to job record.”
- **Runtime** · `crates/cli/src/runtime.rs` · “See where a new source is registered.”

Label the API and example rows “Browse the plugin API” and “Open the RSS example”. Link “Read the contributor guide” to `CONTRIBUTING.md#sources`. Avoid duplicate links. Use a small outbound arrow on links to GitHub. Name files in visible text.

### Preconditions for publishing the copy

The extension contract is version 0.1.0, separate from the app release number. Check `crates/plugin-api/src/registry.rs` before changing registration claims. Channels use their own runtime wiring. Approval rules still apply. Keep contribution terms aligned with the license in force when the page ships.

## 10 / Questions, footer and search previews

### Copy · FAQ

Use independent native disclosures. Use fragments `#try`, `#uptime`, `#cost`, `#accounts`, `#forms` and `#fork` in order. Expand on deep link. Keep the answer in the HTML.

> **Can I try it without adding a real résumé?** Choose the offline demo for simulated jobs and a sample profile. A dry run with live providers can still visit sites, call a model and fill forms. It blocks email delivery and submission.

> **Does it run when I close my laptop?** The worker needs a computer that’s awake and online. It can keep going after you close chat. If your laptop sleeps, use an always-on host for scheduled searches.

> **What does it cost?** You can run the open-source software yourself. Hosted model providers may charge for usage. Running a model locally uses your own hardware.

> **Do I need Gmail or Telegram?** You can review matches and drafts in the terminal. Connect Gmail for email delivery and reply tracking. Add Telegram if you want digests and approvals on your phone.

> **What if an employer asks something the agent can’t answer?** Supply the missing answer or finish the form yourself. Some sites require a manual step such as a CAPTCHA.

> **Can I change the agent?** Yes. Fork the repository, change the Rust code and build your own version. The contributor guide covers sources, models, hooks and review channels.

### Copy · footer

> **Get Hired** · An open-source job search agent you run yourself.

> Product · Demo · How it works · Install · FAQ

> Developers · Plugins · GitHub · Contribute · Report an issue

> Get Hired contributors · MIT license · Back to top

Use a dark pine band. On hover or keyboard focus, draw the last 24px of the rule toward the mark over 180ms. Keep it still in reduced motion. Pair the standalone mint mark with the return link on the right. Its diagonal finishes the thin rule above the credits. Use normal text for the product name. Stack links in two columns on phones, then one if needed. Section 14 controls license wording.

### Metadata

**Title** · Get Hired | Open-source job search agent

**Description** · Run scheduled job searches on your machine. See why roles match your résumé, review drafted emails and approve applications from the terminal or Telegram.

Use the same copy for social previews. Use a static 1200 × 630 composition of the mark and sample with “Sample job” visible. Set canonical and preview URLs only after verifying the deployed origin.


## 11 / Motion and interaction rules

### Taskbar and sample

Use a 68px sticky header, 60px on phones. Align the active underline with the chevron’s lower edge. Keep the mark still on the left, links centered, GitHub and Install right. On scroll add a hairline and slide a small green underline to the current section in 160ms. Under 768px expose Install and Menu. Open a normal navigation disclosure below the bar, close on selection or Escape and restore focus on dismissal. Keep “Pause motion” or “Resume motion” available in the bar, including on mobile. An icon button can carry those labels.

Visitors choose Match, Evidence or Draft. No timer moves them. Preserve the sample header and height across changes using overlapping grid areas sized by the longest view. Crossfade over 160ms with at most 6px travel. When Evidence opens, reveal the fine connector over 260ms from the phrase to the résumé bullet. On phones use a vertical rule. Finish instantly on rapid input.

### Green light and scroll

Translate the supplied reference into a cropped field behind the paper. Use tiny 1 × 2px marks on a 6 × 8px grid, fading at the edges. A radial emerald pool rises from the lower center against pine. Move only its separate layer by up to 12px over a 16s round trip. On fine pointers the glow follows up to 20px from center, easing home on exit over 320ms. Static on touch.

During the first 220px of natural scrolling, move the light up another 16px and strengthen the first divider. Reverse on return. No pinned viewport, scroll capture, content fade-out or extra spacer. Use CSS scroll timelines when supported and a static divider elsewhere. Favor transform and opacity per [web.dev’s animation guide](https://web.dev/articles/animations-guide).

### Command and recording

Hold the full install command for 4s, delete at 32ms per character, type at 62ms and repeat. Animate a decorative mask over the canonical text. Freeze fully visible on hover, focus, selection or copy. Pause the effect offscreen.

Loop the muted video inline while at least half visible, pausing when it leaves or the tab hides. Honor explicit pauses across scrolling. Chapter selection seeks after metadata, preserves a paused state and updates the active chapter. At loop reset the current label. If autoplay is blocked, show Play. Explicit play always works.

## 12 / Accessibility and performance budget

### Native first

Use one H1, ordered headings, semantic regions, a “Skip to content” link, and anchor offsets that clear the sticky bar. With JavaScript disabled, show all sample views in order, expanded navigation, selectable commands, native video controls, transcript and FAQ. Hide controls that require JavaScript until ready. If a feature fails, leave the rest operable.

Enhance the sample with the [WAI tabs pattern](https://www.w3.org/WAI/ARIA/apg/patterns/tabs/). Use roving focus, Left/Right, Home/End and Enter/Space. Mark selected and controlled panels. Remove hidden panels from keyboard and accessibility order. When a panel action opens another view, move focus to its selected tab. Never trap focus.

### Comfort and control

- Use conspicuous 3px focus outlines with 3px offset. Target 44 × 44px hit areas, 4.5:1 body text, 3:1 large text and essential control edges. Test [contrast](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html), [control visibility](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) and [unobscured focus](https://www.w3.org/WAI/WCAG22/Understanding/focus-not-obscured-minimum.html).
- Respect reduced motion on load and changes. Stop glow, mouse tracking, masking, smooth scrolling, autoplay and automatic looping. Show full code, poster and explicit play. The [pause control](https://www.w3.org/WAI/WCAG22/Understanding/pause-stop-hide.html) stops all ongoing effects and playback, retaining the choice locally when possible. Resume must respect separate manual pauses.
- Copy the exact displayed version. Announce “Command copied” once in a polite status, visibly confirm for 2s, and keep width stable. On denial select the full command and show “Select the command and copy it manually.” Keep this visible even at 320px.

### Proposed budgets · measure before launch

Initial compressed transfer ≤175 KiB including the local 36 KiB font and 28 KiB poster. JavaScript ≤12 KiB compressed. No third-party scripts or page framework. Reserve video dimensions. Load the 1.04 MiB movie on request or at the playback threshold. With Save-Data, fetch on request only. Stop offscreen timers and idle animation frames.

Aim for [Core Web Vitals](https://web.dev/articles/vitals) at the 75th percentile on mobile and desktop separately. LCP ≤2.5s, INP ≤200ms, CLS ≤0.1. Report lab tests as estimates until field data exists.

## 13 / Release check for the install command

**Maintainer decision, independent of design.** The public [npm registry record](https://registry.npmjs.org/get-hired) checked on 16 December 2026 showed `latest` at 0.1.1 and `beta` at 0.1.2. [npm uses latest by default](https://docs.npmjs.com/cli/v12/commands/npm-dist-tag/). Recheck these mutable tags before choosing copy.

### Why this affects visitors

Version 0.1.1 requests unscoped binaries. Its Windows dependency `get-hired-win32-x64` returned 404. The wrapper can install without a missing optional binary and then fail to start. Version 0.1.2 references the published `@nonseer010/get-hired-linux-x64` and `@nonseer010/get-hired-win32-x64`. Both entry versions declare MIT.

### Which text to show

- **Preferred launch state.** After an unqualified install works on both systems, show `npm install -g get-hired` everywhere. Keep the entry package unscoped. Remove all temporary beta language.
- **While the current tags persist.** If both pinned installs pass, use `npm install -g get-hired@0.1.2` in both strips. Label “Beta · 0.1.2” and add “This beta includes the Windows installation fix.” Use a single explicit version for both platforms.
- **If a platform fails.** State which build is available and suppress the broken recommendation for that platform. If neither passes, replace the command with “Read the setup guide” and keep the sample usable.

### Release checklist

```text
npm view get-hired dist-tags --json
npm view get-hired@latest optionalDependencies engines license --json
npm view get-hired@0.1.2 optionalDependencies engines license --json
npm view @nonseer010/get-hired-linux-x64@0.1.2 os cpu license
npm view @nonseer010/get-hired-win32-x64@0.1.2 os cpu license
```

On clean Windows and Linux x64 runners with Node 26 and npm 12, install each candidate in an isolated global prefix. Confirm the command resolves there, execute `get-hired --version` and open the offline demo. Record the result, including the unpinned test after any tag change. The maintainer owns release promotion. The website never changes tags or fetches registry data at runtime.

## 14 / Move to Apache License 2.0

**Separate change, owned by the maintainer.** Treat Apache-2.0 as the target for future distributions. Today the repository and published npm versions identify MIT. Nothing in this brief changes those terms.

### 1. Confirm authority and scope

Inventory authored code, outside contributions, imports, assets and bundled dependencies. Document the authority to license each part, obtain permissions where needed and resolve unclear ownership before an Apache-only claim. Preserve the copyright and permission notice for retained [MIT material](https://opensource.org/license/mit). Keep older releases and their original terms intact. Seek legal review if the scope is uncertain.

Review [Apache 2.0 sections 2–5](https://www.apache.org/licenses/LICENSE-2.0) and the [ASF FAQ](https://www.apache.org/foundation/license-faq.html). Include the full license, required change notices and relevant attribution on redistribution. Carry applicable NOTICE content forward. Decide whether a project NOTICE is appropriate. Document terms for future contributions. Preserve the DM Sans and Lucide licenses and bundled dependency notices.

### 2. Align metadata and packaged files

- Update `LICENSE`, `README.md`, `CONTRIBUTING.md`, release notes and applicable site links together. Set `license = "Apache-2.0"` under `[workspace.package]` after the version line. Inherit it via `license.workspace = true` in all ten [Cargo manifests](https://doc.rust-lang.org/cargo/reference/workspaces.html).
- In `scripts/package_native.py` change all three npm manifests and the wheel’s current 2.1 License field. Use `Apache-2.0` for npm and “Apache License 2.0” for the wheel. [License-Expression requires metadata 2.4](https://packaging.python.org/en/latest/specifications/core-metadata/). Check license files, required notices, wheel RECORD and native archives.
- Extend the shared `source_files` list in `scripts/package_windows_launcher.py` if notices are added. Rebuild both root launchers, run both packagers with `--check` and inspect archives and repaired wheels. Preserve third-party notices. Add packaging assertions.

### 3. Switch public wording only when true

For a source-only transition use “Source · Apache License 2.0” and “npm 0.1.2 · MIT” if that is the displayed build. Otherwise label the actual release. Once aligned use “Apache License 2.0”. Link to the corresponding terms. Use a [new release version](https://docs.npmjs.com/cli/v12/commands/npm-publish/), with both scoped binaries published before the wrapper. Never relabel an existing artifact.


## 15 / Build order for Sol

### P0 · Verify and preserve

Read the current working tree first. Preserve unrelated edits and leave deleted landing assets out. Confirm the npm and license states in sections 13–14. Reuse native HTML, CSS and JS. There is no landing-page package manifest. Node 26 and npm 12 are suitable for checks. Leave the application’s separate Playwright sidecar alone.

### P1 · Deliver a complete static story

- **`landing_page/index.html`** · Replace the opening, repeated workflow panels and feature tiles with sections 05–10. Maintain anchor IDs and source order. Build the sample, command, video fallback, file links and FAQ as usable HTML first.
- **`landing_page/style.css`** · Apply section 04. Start at 320px. Establish the reading order, sample sheet, taskbar and generous desktop spacing before motion. Remove the oversized sticky opening, iris and obsolete stage rules.
- **Links** · Use [the repository](https://github.com/Naseer-010/Get-hired), [issue tracker](https://github.com/Naseer-010/Get-hired/issues), [npm package](https://www.npmjs.com/package/get-hired) and [setup guide](https://github.com/Naseer-010/Get-hired/blob/master/docs/interactive-cli.md). Resolve file paths against `/blob/master/` in that repository. Verify branch, fragments, license and all external links before shipping.

### P2 · Add only the interactions that help

- **`landing_page/app.js`** · Replace `drawOpening`, `measureOpening`, scroll-driven `inert` toggles and old stage switching. Add independent navigation, sample, clipboard, motion and video controls. Read command text from one canonical value. Assert both static copies agree. Keep pointer updates to one animation frame per change.
- **Media and identity** · Reuse `mark.svg`, `icons.svg`, `sans.woff2`, poster and movie. Correct captions, chapter labels and transcript together. Keep attribution files. Add the static social image after core checks.
- **Verify content** · Trace PulseStream to `crates/sources/src/faux.rs`, the score and draft to `crates/cli/src/runtime.rs`, and the résumé to `crates/cli/src/profile.rs`. Cross-check operations against `docs/interactive-cli.md` and `docs/verification.md`.

### P3 · Document and ship separately

Update `landing_page/DESIGN.md` and `landing_page/README.md` after validation. Keep website, licensing and release operations separate. If time is tight, omit pointer drift and command animation first. Protect evidence, copy, setup and accessibility.

## 16 / Acceptance and release review

### Validate the premise with five short sessions

Include a first-time CLI user, a phone visitor, a privacy-conscious candidate and a Rust contributor among the five. Record misunderstandings in their own words. Use these proposed targets to decide which parts need another pass.

- After five seconds, can at least four explain what runs in the background? Does everyone understand that sending and submitting require review?
- Without hints, can four find the source of “60%” within 20 seconds and copy the right command within 10 seconds of asking?
- Ask what happens with a sleeping laptop, a hosted model and a browser upload. Correct any belief that all processing stays local or that approval prevents all network activity.
- Can the contributor find a real adapter and explain how to add a job board within a minute? If they expect an in-app marketplace, revise the plugin copy.

### Functional test matrix

- **Viewports** · 320, 360, 390, 768, 1024, 1280, 1440 and 1920px. Check short landscape, 200% zoom and 320px reflow. Test Chrome, Firefox, Safari, iOS Safari and Android Chrome. No horizontal page scroll, clipped beta pin, blocked anchors or moving controls.
- **Inputs** · Keyboard-only, touch, mouse and a screen reader. Verify skip link, mobile menu, active tabs, focus return, section links, clipboard refusal, FAQ deep links, initial and live reduced motion, storage denial and disabled JavaScript.
- **Media** · Seek before load, pause, scroll away and back, switch tabs, play through two loops and test blocked autoplay, Save-Data, failed video and missing captions. Verify full transcript, chapter resets and no automatic replay after manual pause.
- **Delivery** · Confirm both command strings and copied contents match release checks. Verify license wording, URLs, no executables in the landing directory, no third-party requests on load and the section 12 budgets. Test three cold mobile loads and record the median.

### Handoff evidence

Attach desktop and phone captures, a short keyboard walkthrough and the release checklist. If animation fails, ship the static version. If an install or license claim fails, use the verified fallback. Keep the last working static bundle for rollback and retest install text before restoring it.

