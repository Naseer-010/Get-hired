# Get Hired visual system

The landing page puts one example next to the npm command. PulseStream’s sample match leads to a résumé excerpt and then to an example email waiting for review. The terminal recording below shows how the actual CLI presents its queue, drafts and profile.

| Surface | Layout and interaction |
| --- | --- |
| Header | Sticky mark and section navigation with a sliding underline. The mobile menu and the motion preference stay within reach. |
| Hero | Warm paper, dark text and a green halftone field around the sample. A CSS glow drifts on desktop and follows a fine pointer. Scroll moves the glow within the hero. |
| Sample | A keyboard-operable tab list keeps all three views within a stable sheet. A green rule connects the claim to its résumé excerpt. |
| Terminal demo | Muted inline MP4, native playback and captions, chapter buttons and a readable transcript. Visibility controls looping, and a manual pause persists through scroll. |
| Setup | Copy buttons use the full displayed npm command. The lower prompt types and deletes a decorative copy while keeping the underlying command selectable. |
| Community | Real Rust extension files, a contributor guide, independent FAQ disclosures and a footer that uses the original mark. |

The page uses local DM Sans, native controls and progressive enhancement. JavaScript is optional for reading the sample, selecting the commands, playing the recording and opening disclosures. Reduced motion disables decorative effects and autoplay. The motion control also pauses the video. Save-Data or an autoplay block leaves playback to the visitor.

## Before publishing

Check 320–1920px widths, keyboard navigation, touch targets, zoom, deep links and clipboard refusal. Confirm the install pin against the [published-package workflow](../.github/workflows/npm-registry-smoke.yml) and check that the package and repository license labels match. The project requirements and acceptance targets are in the [redesign brief](../docs/landing-page-redesign.md).
