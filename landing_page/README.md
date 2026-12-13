# Get Hired landing page

Serve this directory as a static site. For a local preview run
`python3 -m http.server 4173 --bind 127.0.0.1` here and open http://localhost:4173/.
No package installation or build is required.

After rebuilding either launcher, run these commands from this directory before publishing.

```sh
cp ../Get-Hired-Windows.cmd ../Get-Hired-Linux.run .
cmp ../Get-Hired-Windows.cmd Get-Hired-Windows.cmd
cmp ../Get-Hired-Linux.run Get-Hired-Linux.run
```

Keep both files on the same origin as the HTML and serve them as downloads.
The video captures the chat console and terminal workspace in the offline demo. The browser loads the video when playback starts. The hero uses separate desktop and mobile WebP crops and skips the scroll transition when reduced motion is enabled. See [the visual direction](DESIGN.md).
DM Sans and Lucide are bundled with their respective licenses in OFL.txt and LUCIDE-LICENSE.txt.
