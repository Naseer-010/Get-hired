DM Sans, dark blue ink #17182a, white #fcfcfe, violet accent #5142a3, 1160px shell.

```css
@font-face {
  font-family: DM Sans;
  src: url(sans.woff2) format('woff2');
  font-weight: 100 1000;
  font-display: swap;
}
:root {
  color-scheme: light;
  --ink: #17182a;
  --muted: #53586e;
  --accent: #5142a3;
  --line: #dfe0ea;
  --shell: 1160px;
}
*,
*::before,
*::after {
  box-sizing: border-box;
}
html {
  scroll-behavior: smooth;
}
body {
  margin: 0;
  color: var(--ink);
  background: #fcfcfe;
  font:
    500 16px/1.55 'DM Sans',
    system-ui,
    sans-serif;
}
h1,
h2,
h3,
p,
figure {
  margin: 0;
}
a {
  text-decoration: none;
  color: inherit;
}
button {
  font: inherit;
  cursor: pointer;
  color: inherit;
}
[hidden] {
  display: none !important;
}
:focus-visible {
  outline: 2px solid #7864ec;
  outline-offset: 4px;
}
[id] {
  scroll-margin-top: 85px;
}
.icon {
  width: 1.15em;
  height: 1.15em;
  flex: none;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.8;
  stroke-linecap: round;
  stroke-linejoin: round;
  vertical-align: -0.17em;
}
.shell {
  width: min(var(--shell), calc(100% - 88px));
  margin-inline: auto;
}
.skip {
  position: fixed;
  left: 10px;
  top: 10px;
  z-index: 30;
  padding: 0.5em 1em;
  background: white;
  transform: translateY(-160%);
}
.skip:focus {
  transform: none;
}
.topbar {
  position: sticky;
  top: 0;
  z-index: 10;
  background: #f9f9fdea;
  border-bottom: 1px solid #28224b10;
  backdrop-filter: blur(18px);
}
.nav,
nav,
.brand,
.button,
.actions,
.split {
  display: flex;
  align-items: center;
}
.nav {
  height: 66px;
  justify-content: space-between;
}
.brand {
  gap: 10px;
  font-size: 19px;
  font-weight: 800;
  letter-spacing: -0.05em;
  white-space: nowrap;
}
nav {
  gap: 35px;
  font-size: 14px;
  color: #45475d;
}
nav a:hover,
.footer a:hover {
  color: var(--accent);
}
.button {
  border-radius: 12px;
  background: #292641;
  color: white;
  gap: 9px;
  justify-content: center;
  min-height: 48px;
  padding: 0 17px;
  font-size: 14px;
  font-weight: 700;
  transition:
    background 0.22s,
    transform 0.22s;
}
.button:hover {
  background: #4e407d;
  transform: translateY(-2px);
}
.nav-download {
  min-height: 38px;
  padding-inline: 14px;
}

.hero {
  position: relative;
  isolation: isolate;
  overflow: clip;
  padding: 79px 0 31px;
  background: linear-gradient(180deg, #f7f7fd 0%, #edebf9 58%, #f6f6fc 100%);
}
.hero .shell {
  position: relative;
}
.hero-copy {
  text-align: center;
  position: relative;
  z-index: 2;
}
.kicker {
  font-size: 13px;
  letter-spacing: 0.085em;
  font-weight: 800;
  text-transform: uppercase;
  color: var(--accent);
}
.kicker .icon {
  margin-right: 4px;
}
h1,
h2,
h3 {
  font-weight: 670;
  letter-spacing: -0.073em;
  line-height: 1.04;
}
h1 {
  margin-top: 13px;
  font-size: clamp(62px, 8vw, 115px);
  line-height: 0.94;
}
h1 em {
  font-style: normal;
  color: #51438e;
}
.hero-sub {
  color: #4d5066;
  max-width: 535px;
  margin: 23px auto 25px;
  font-size: 19px;
  line-height: 1.48;
  text-wrap: pretty;
}
.actions {
  justify-content: center;
  gap: 10px;
}
.split {
  position: relative;
  background: #292641;
  border-radius: 12px;
  color: white;
}
.split .button {
  border-radius: 12px 0 0 12px;
}
.split .button:hover {
  transform: none;
}
.secondary {
  color: #292641;
  background: #ffffff9e;
  border: 1px solid #c9c5dd;
}
.secondary:hover {
  background: white;
}
#toggle {
  width: 42px;
  height: 48px;
  border: 0;
  border-left: 1px solid #ffffff2e;
  border-radius: 0 12px 12px 0;
  background: none;
  display: grid;
  place-items: center;
}
#toggle:hover,
#toggle[aria-expanded='true'] {
  background: #4e407d;
}
#platforms {
  position: absolute;
  top: calc(100% + 7px);
  inset-inline: 0;
  background: white;
  color: var(--ink);
  padding: 5px;
  box-shadow: 0 12px 36px #251d5d30;
  border: 1px solid var(--line);
  border-radius: 12px;
  text-align: left;
}
#platforms a {
  display: flex;
  justify-content: space-between;
  gap: 5px;
  padding: 9px;
  border-radius: 7px;
}
#platforms a:hover {
  background: #eeebfb;
}
#platforms small {
  color: var(--muted);
}
.compat {
  display: flex;
  justify-content: center;
  align-items: center;
  gap: 9px;
  font-size: 12px;
  margin-top: 13px;
  color: #545770;
}
.compat span {
  width: 4px;
  height: 4px;
  border-radius: 50%;
  background: #7b7491;
}
.hero-art {
  position: absolute;
  inset: 0;
  z-index: -1;
  pointer-events: none;
  background:
    radial-gradient(ellipse 38% 34% at 7% 72%, #a6b0f46b, transparent 95%),
    radial-gradient(ellipse 45% 39% at 95% 69%, #c1a5f47a, transparent 95%);
}
.hero-art i {
  position: absolute;
  top: 50%;
  left: 50%;
  width: min(1280px, 125%);
  height: 420px;
  border-radius: 50%;
  border: 1px solid #8073b927;
  transform: translate(-50%, -11%) rotate(-12deg);
  box-shadow:
    0 0 32px #b7a6f122,
    inset 0 0 20px #ffffff50;
  animation: orbit 11s ease-in-out infinite alternate;
}
.hero-art i:nth-child(2) {
  width: min(1450px, 144%);
  height: 485px;
  animation-delay: -4s;
}
.hero-art i:nth-child(3) {
  width: min(1580px, 158%);
  height: 550px;
  animation-delay: -8s;
}
@keyframes orbit {
  to {
    transform: translate(-50%, -12%) rotate(-9deg);
  }
}
@keyframes enter {
  from {
    opacity: 0;
    transform: translateY(22px);
  }
  to {
    opacity: 1;
    transform: none;
  }
}
.hero-copy {
  animation: enter 0.65s both;
}
.product {
  max-width: 935px;
  margin: 41px auto 0;
  animation: enter 0.8s 0.12s both;
}
.product-frame,
.recording {
  border: 1px solid #48475d;
  border-radius: 18px;
  overflow: hidden;
  color: #f5f4ff;
  background: #161728;
}
.product-frame {
  box-shadow:
    0 18px 56px #3b2e6a40,
    0 0 0 7px #ffffff66;
}
.window-bar {
  background: #202137;
  display: grid;
  grid-template-columns: 1fr auto 1fr;
  align-items: center;
  min-height: 42px;
  gap: 10px;
  padding: 0 15px;
  color: #c1bed8;
  font:
    12px ui-monospace,
    monospace;
}
.window-dots {
  display: flex;
  gap: 5px;
}
.window-dots i {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #676482;
}
.window-dots i:first-child {
  background: #a290d7;
}
.window-state {
  justify-self: end;
  white-space: nowrap;
  font-size: 11px;
}
.window-state i {
  display: inline-block;
  width: 6px;
  height: 6px;
  margin-right: 2px;
  border-radius: 50%;
  background: #a0edcb;
  animation: beacon 3s infinite;
}
@keyframes beacon {
  50% {
    box-shadow: 0 0 0 5px #a0edcb20;
  }
}
.product-body {
  display: grid;
  grid-template-columns: 1.6fr 1fr;
  gap: 17px;
  padding: 23px;
}
.product-heading {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 13px;
}
.product-heading p {
  font-size: 16px;
  font-weight: 750;
  line-height: 1.3;
}
.product-frame small {
  display: block;
  color: #b5b3cd;
  font-size: 11px;
}
.product-icon,
.company {
  width: 35px;
  height: 35px;
  border-radius: 8px;
  display: grid;
  place-items: center;
  flex: none;
}
.product-icon {
  background: #3a305d;
  color: #d2c5ff;
}
.match {
  display: grid;
  grid-template-columns: auto 1fr auto;
  align-items: center;
  gap: 10px;
  margin-top: 6px;
  padding: 7px 9px;
  border: 1px solid #393a51;
  border-radius: 9px;
  font-size: 13px;
}
.match strong {
  font-weight: 650;
  line-height: 1.25;
  display: block;
}
.match.selected {
  border-color: #6f61ab;
  background: #28253e;
}
.company {
  width: 28px;
  height: 28px;
  background: #3e355b;
  color: #dfd0fc;
}
.co-two {
  background: #284740;
  color: #a0eed1;
}
.co-three {
  background: #293756;
  color: #bfd8fb;
}
.score {
  color: #afebce;
  font:
    600 12px ui-monospace,
    monospace;
}
.score.neutral {
  color: #c5bfdc;
}
.product-side {
  align-self: center;
}
.approval {
  border: 1px solid #65588b;
  border-radius: 10px;
  padding: 15px;
  background: linear-gradient(145deg, #382e56, #262336);
}
.approval span {
  display: block;
}
.approval-label {
  color: #d5c4fd;
  font-size: 11px;
}
.approval-title {
  font-weight: 750;
  margin-top: 9px;
}
.approval-copy,
.product-note,
.approval-link {
  color: #c3bed8;
  font-size: 11px;
}
.approval-link {
  margin-top: 12px;
  font-weight: 750;
  color: #ddd0ff;
}
.product-note {
  padding: 10px 0 0 5px;
}
figcaption {
  text-align: center;
  font-size: 12px;
  margin-top: 12px;
  color: var(--muted);
}
figcaption a {
  text-decoration: underline;
  text-underline-offset: 2px;
}

.section {
  padding-block: clamp(73px, 9vw, 125px);
}
.section-heading {
  display: grid;
  grid-template-columns: 1.5fr 1fr;
  gap: 38px;
  align-items: end;
  margin-bottom: 37px;
}
h2 {
  font-size: clamp(48px, 6.1vw, 86px);
  margin-top: 8px;
}
.section-heading > p,
.install-copy > p:last-child {
  color: var(--muted);
  font-size: 18px;
  max-width: 36ch;
  text-wrap: pretty;
}
.explorer {
  border-radius: 23px;
  background: #f0eef9;
  border: 1px solid #ded9ee;
  overflow: hidden;
}
.stage-tabs {
  padding: 13px;
  border-bottom: 1px solid #ded9ee;
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  gap: 8px;
}
.stage-tabs button {
  border: 1px solid transparent;
  background: none;
  border-radius: 10px;
  padding: 11px 5px;
  font-size: 14px;
  font-weight: 750;
}
.stage-tabs button .icon {
  margin-right: 4px;
}
.stage-tabs button:hover {
  background: #e4dff3;
}
.stage-tabs button[aria-pressed='true'] {
  background: #fff;
  color: var(--accent);
  border-color: #dcd5ef;
  box-shadow: 0 3px 6px #3424510b;
}
.stage {
  display: grid;
  grid-template-columns: 1fr 1.05fr;
  align-items: center;
  gap: 29px;
  padding: 32px;
  min-height: 275px;
}
.stage + .stage {
  border-top: 1px solid #ded9ee;
}
.stage.is-active {
  animation: enter 0.35s ease both;
}
.stage-copy h3,
.feature h3 {
  font-size: clamp(29px, 3vw, 43px);
  margin-bottom: 11px;
}
.stage-copy p,
.feature p {
  color: var(--muted);
  max-width: 49ch;
}
.stage-visual {
  display: grid;
  align-content: center;
  min-height: 185px;
  padding: 19px;
  border-radius: 14px;
  background: radial-gradient(ellipse at top left, #c5bbee, #e2ddf5 73%);
}
.signal {
  display: flex;
  align-items: center;
  gap: 11px;
  border: 1px solid #ffffff90;
  background: #ffffffdd;
  box-shadow: 0 8px 21px #4e407d24;
  padding: 11px;
  border-radius: 12px;
}
.signal-icon,
.feature-icon {
  display: grid;
  place-items: center;
  background: #eae4ff;
  color: #514289;
  width: 41px;
  height: 41px;
  flex: none;
  border-radius: 11px;
  font-size: 20px;
}
.signal small,
.notification small {
  display: block;
  color: var(--muted);
}
.signal b {
  margin-inline-start: auto;
  color: var(--accent);
}
.signal-tags {
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
  margin-top: 11px;
}
.signal-tags span {
  padding: 4px 8px;
  border-radius: 20px;
  background: #f8f5ff;
  font-size: 11px;
  color: #454064;
}

.demo-section {
  background: #141420;
  color: #faf9ff;
}
.demo-section .kicker {
  color: #c6b4ff;
}
.demo-section .section-heading > p,
.demo-section figcaption {
  color: #c5c2d5;
}
.recording {
  background: #10131e;
}
.player {
  position: relative;
}
.player video {
  width: 100%;
  display: block;
  aspect-ratio: 1200/656;
}
#play {
  width: 68px;
  height: 68px;
  position: absolute;
  top: 50%;
  left: 50%;
  transform: translate(-50%, -50%);
  background: #e1d9ff;
  box-shadow:
    0 0 0 8px #b7a0ff4d,
    0 10px 30px #1414219c;
  border-radius: 50%;
  border: 0;
  color: #22183e;
  display: grid;
  place-items: center;
  font-size: 25px;
  transition: background 0.2s;
}
#play:hover {
  background: #fff;
}
#play .icon {
  margin-left: 2px;
  fill: currentColor;
}
.demo-section figcaption {
  margin: 0;
  padding: 10px;
  border-top: 1px solid #48475d;
}
.transcript {
  max-width: 900px;
  margin: 9px auto -12px;
  color: #d8d2ef;
}
.transcript summary {
  font-size: 14px;
}
.transcript p {
  color: #c5c2d5;
}

.capabilities {
  display: grid;
  grid-template-columns: repeat(6, 1fr);
  gap: 14px;
}
.feature {
  grid-column: span 2;
  background: #f0f0f5;
  border-radius: 21px;
  padding: 26px;
  min-height: 265px;
}
.feature.large {
  grid-column: span 4;
}
.feature-icon {
  margin-bottom: 15px;
}
.feature.violet {
  background: #eeebfa;
}
.feature.mint {
  background: #e8f3ef;
}
.feature.mint .feature-icon {
  background: #cde9de;
  color: #22544b;
}
.model-flow {
  margin-top: 18px;
  display: flex;
  align-items: center;
  gap: 9px;
  flex-wrap: wrap;
}
.model-flow span {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  background: #fff;
  color: #463963;
  border: 1px solid #e1dceb;
  border-radius: 8px;
  padding: 6px 8px;
  font-size: 12px;
  font-weight: 720;
}
.model-flow i {
  width: 22px;
  height: 1px;
  background: #8374a5;
}
.model-flow div {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}
.notification {
  display: flex;
  align-items: center;
  gap: 8px;
  max-width: 340px;
  margin-top: 16px;
  padding: 7px;
  background: white;
  border: 1px solid #e1dceb;
  border-radius: 11px;
  font-size: 12px;
}
.notification .feature-icon {
  width: 32px;
  height: 32px;
  margin: 0;
  font-size: 15px;
}
.notification > span:last-child {
  margin-left: auto;
  padding-inline: 4px;
  color: var(--muted);
}

.install {
  background: radial-gradient(ellipse at 72% 70%, #e4ddf9, #f4f1fb 70%);
}
.install .shell {
  display: grid;
  grid-template-columns: 1fr 1.38fr;
  align-items: center;
  gap: 30px;
}
.install-copy > p:last-child {
  margin-top: 17px;
}
.download-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
}
.download-card {
  padding: 19px;
  border: 1px solid #ded7f0;
  background: #ffffffcb;
  border-radius: 16px;
  min-width: 0;
}
.download-card h3 {
  font-size: 28px;
}
.download-card p {
  font-size: 14px;
  color: var(--muted);
  margin: 8px 0;
  min-height: 44px;
}
.download-card .button {
  font-size: 13px;
  padding-inline: 8px;
}
.download-card small,
.download-card pre {
  display: block;
  margin-top: 10px;
  color: var(--muted);
  font:
    11px/1.55 ui-monospace,
    monospace;
}
.download-card pre {
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
.faq {
  display: grid;
  grid-template-columns: 1fr 1.38fr;
  gap: 46px;
}
.faq details {
  border-bottom: 1px solid var(--line);
}
.faq details:first-child {
  border-top: 1px solid var(--line);
}
summary {
  cursor: pointer;
  list-style: none;
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 13px;
  font-size: 17px;
  font-weight: 750;
  padding: 15px 0;
}
summary::-webkit-details-marker {
  display: none;
}
summary .icon {
  transition: transform 0.22s;
}
details[open] summary .icon {
  transform: rotate(45deg);
}
details p {
  color: var(--muted);
  padding-bottom: 15px;
}
.footer {
  border-top: 1px solid var(--line);
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding-block: 25px;
}
.footer > div {
  display: flex;
  gap: 16px;
  font-size: 13px;
}

@media (max-width: 930px) {
  .shell {
    width: calc(100% - 48px);
  }
  .feature,
  .feature.large {
    grid-column: span 3;
  }
  .install .shell {
    grid-template-columns: 1fr;
  }
  .install-copy h2 br {
    display: none;
  }
}
@media (max-width: 680px) {
  .shell {
    width: calc(100% - 32px);
  }
  .nav {
    height: 58px;
  }
  .nav .brand {
    font-size: 17px;
    gap: 6px;
  }
  .nav .brand img {
    width: 28px;
    height: 28px;
  }
  nav {
    gap: 12px;
    font-size: 12px;
  }
  .nav-download {
    font-size: 12px;
    min-height: 34px;
    padding-inline: 9px;
  }
  .nav-download .icon,
  nav a:last-child {
    display: none;
  }
  .hero {
    padding-top: 51px;
  }
  h1 {
    font-size: clamp(47px, 9.4vw, 65px);
  }
  .hero-sub {
    font-size: 16px;
    margin-block: 18px;
  }
  .button {
    min-height: 43px;
    padding-inline: 11px;
  }
  #toggle {
    height: 43px;
    width: 33px;
  }
  .nav-download {
    min-height: 34px;
  }
  .product {
    margin-top: 32px;
  }
  .product-body {
    grid-template-columns: 1fr;
    padding: 12px;
    gap: 10px;
  }
  .match.third,
  .product-note {
    display: none;
  }
  .approval {
    padding: 9px;
  }
  .approval-title {
    margin-top: 2px;
    font-size: 14px;
  }
  .approval-link {
    margin-top: 4px;
  }
  .window-bar {
    min-height: 36px;
    padding-inline: 7px;
    font-size: 10px;
  }
  .window-state {
    font-size: 9px;
  }
  .section-heading,
  .faq {
    grid-template-columns: 1fr;
    gap: 13px;
  }
  .section-heading {
    margin-bottom: 24px;
  }
  .section-heading br,
  .faq h2 br {
    display: none;
  }
  .section-heading > p {
    font-size: 16px;
  }
  .stage-tabs {
    padding: 7px;
    gap: 4px;
  }
  .stage-tabs button {
    font-size: 12px;
  }
  .stage-tabs button .icon {
    display: block;
    margin: 0 auto 5px;
  }
  .stage {
    grid-template-columns: 1fr;
    gap: 13px;
    padding: 15px;
  }
  .stage-visual {
    min-height: 122px;
    padding: 10px;
  }
  .signal {
    font-size: 13px;
  }
  .feature,
  .feature.large {
    grid-column: 1/-1;
    min-height: 0;
    padding: 17px;
  }
  .download-card {
    padding: 12px;
  }
  .download-card .button {
    font-size: 12px;
  }
  #play {
    width: 46px;
    height: 46px;
    font-size: 18px;
  }
}
@media (max-width: 390px) {
  nav a:first-child {
    display: none;
  }
  .actions .button {
    font-size: 12px;
  }
  .download-grid {
    grid-template-columns: 1fr;
  }
}
@media (prefers-reduced-motion: no-preference) {
  .reveal.in-view {
    animation: enter 0.65s both;
  }
}
@media (prefers-reduced-motion: reduce) {
  html {
    scroll-behavior: auto;
  }
  *,
  *::before,
  *::after {
    animation: none !important;
    transition: none !important;
  }
}

.approval-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
.approval-link:hover {
  color: #fff;
  text-decoration: underline;
  text-underline-offset: 3px;
}
.chapters {
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  border-top: 1px solid #48475d;
}
.chapters button {
  background: #202137;
  padding: 12px 8px;
  border: 0;
  transition: background 0.2s;
  font-size: 13px;
}
.chapters button + button {
  border-left: 1px solid #48475d;
}
.chapters button:hover,
.chapters button[aria-current='true'] {
  background: #3b3455;
}
.chapters button small {
  color: #c6bfdb;
  margin-inline-start: 4px;
}
.stage.is-active .signal {
  animation: enter 0.38s 0.08s both;
}
.stage.is-active .signal-tags {
  animation: enter 0.38s 0.16s both;
}
@media (max-width: 480px) {
  .chapters {
    grid-template-columns: repeat(2, 1fr);
  }
  .chapters button:nth-child(n + 3) {
    border-top: 1px solid #48475d;
  }
  .chapters button:nth-child(3) {
    border-left: 0;
  }
}
@media (prefers-reduced-motion: no-preference) {
  @supports (animation-timeline: view()) {
    .hero-art {
      animation: hero-travel linear both;
      animation-timeline: view();
      animation-range: exit 0% exit 100%;
    }
    @keyframes hero-travel {
      to {
        transform: translateY(14%) scale(1.08);
      }
    }
  }
}

```
