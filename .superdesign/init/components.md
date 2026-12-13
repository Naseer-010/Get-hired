Static HTML primitives in landing_page/index.html. The download split and native FAQ are tailored to the page.

```html
<div class="split">
                <a class="button" id="installer" href="#install"
                  ><svg class="icon" aria-hidden="true"><use href="icons.svg#download"></use></svg>
                  <span>Download the agent</span></a
                >
                <button
                  id="toggle"
                  aria-expanded="false"
                  aria-controls="platforms"
                  aria-label="Choose operating system"
                >
                  <svg class="icon" aria-hidden="true"><use href="icons.svg#chevron-down"></use></svg>
                </button>
                <div id="platforms" hidden>
                  <a download href="Get-Hired-Windows.cmd">Windows <small>.cmd</small></a>
                  <a download href="Get-Hired-Linux.run">Linux <small>.run</small></a>
                </div>
              </div>
<details>
            <summary>
              Which sources does it search?
              <svg class="icon" aria-hidden="true"><use href="icons.svg#plus"></use></svg>
            </summary>
            <p>
              Choose from YC, Hacker News hiring posts, Greenhouse, Lever, Ashby, Workable, RSS or Atom feeds,
              and optional Remotive listings.
            </p>
          </details>
```
