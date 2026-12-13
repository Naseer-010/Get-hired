const installer = document.querySelector('#installer')
const platforms = document.querySelector('#platforms')
const toggle = document.querySelector('#toggle')
const os = navigator.userAgentData?.platform || navigator.platform
const platform = /Win/.test(os)
  ? 'Windows'
  : /Linux/.test(os) && !/Android|CrOS/.test(navigator.userAgent)
    ? 'Linux'
    : null

if (platform) {
  const download = platforms.querySelector(`[href*="${platform}"]`)
  installer.href = download.href
  installer.download = ''
  installer.querySelector('span').textContent = `Download for ${platform}`
}

function showPlatforms(open) {
  platforms.hidden = !open
  toggle.setAttribute('aria-expanded', String(open))
}

toggle.addEventListener('click', () => showPlatforms(platforms.hidden))
document.addEventListener('click', (event) => {
  if (!event.target.closest('.split')) showPlatforms(false)
})
document.addEventListener('focusin', (event) => {
  if (!event.target.closest('.split')) showPlatforms(false)
})
document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && !platforms.hidden) {
    toggle.focus()
    showPlatforms(false)
  }
})

const stageButtons = document.querySelectorAll('.stage-tabs button')
function selectStage(activeButton) {
  for (const button of stageButtons) {
    const active = button === activeButton
    const stage = document.getElementById(button.getAttribute('aria-controls'))
    button.setAttribute('aria-pressed', String(active))
    stage.hidden = !active
    stage.classList.toggle('is-active', active)
  }
}
selectStage(stageButtons[0])
document.querySelector('.stage-tabs').hidden = false
for (const button of stageButtons) {
  button.addEventListener('click', () => selectStage(button))
}

const play = document.querySelector('#play')
const video = document.querySelector('video')
play.hidden = false
function playRecording() {
  video
    .play()
    .then(() => video.focus())
    .catch(() => {
      play.hidden = true
      video.focus()
    })
}
play.addEventListener('click', playRecording)
video.addEventListener('play', () => {
  play.hidden = true
})
video.addEventListener('emptied', () => {
  play.hidden = false
})

if ('IntersectionObserver' in window) {
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          entry.target.classList.add('in-view')
          observer.unobserve(entry.target)
        }
      }
    },
    { threshold: 0.12 },
  )
  for (const element of document.querySelectorAll('.reveal')) observer.observe(element)
}

const chapterGroup = document.querySelector('.chapters')
const chapters = [...chapterGroup.querySelectorAll('button')]
function selectChapter(time) {
  video.currentTime = time
  updateChapter()
  playRecording()
}

function updateChapter() {
  const active = chapters.findLast((chapter) => Number(chapter.dataset.time) <= video.currentTime)
  for (const chapter of chapters) {
    if (chapter === active) chapter.setAttribute('aria-current', 'true')
    else chapter.removeAttribute('aria-current')
  }
}

for (const chapter of chapters) {
  chapter.addEventListener('click', () => selectChapter(Number(chapter.dataset.time)))
}
video.addEventListener('timeupdate', updateChapter)
updateChapter()
chapterGroup.hidden = false

const opening = document.querySelector('.opening')
const topbar = document.querySelector('.topbar')
const demo = document.querySelector('#demo')
const hero = opening.querySelector('.hero')
const heroCopy = hero.querySelector('.hero-copy')
const scrollCue = hero.querySelector('.scroll-cue')
const motionPreference = matchMedia('(prefers-reduced-motion: reduce)')
let scheduled = false
let openingTop = 0
let travel = 1
let endRadius = 1

function clamp(value) {
  return Math.max(0, Math.min(1, value))
}

function drawOpening() {
  scheduled = false
  const progress = motionPreference.matches ? 0 : clamp((scrollY - openingTop) / travel)
  const fade = clamp(progress / 0.37)
  const cover = clamp((progress - 0.44) / 0.44)
  const title = clamp((progress - 0.8) / 0.15)
  const barBottom = topbar.offsetHeight
  const demoFrame = demo.getBoundingClientRect()
  topbar.classList.toggle(
    'on-dark',
    (cover > 0.96 && demoFrame.top > barBottom) ||
      (demoFrame.top <= barBottom && demoFrame.bottom > barBottom),
  )
  hero.style.setProperty('--zoom', 1 + Math.min(0.44, progress) * 0.8)
  hero.style.setProperty('--copy', 1 - fade)
  hero.style.setProperty('--copy-y', `${-fade * 40}px`)
  hero.style.setProperty('--aperture', endRadius * cover ** 1.65)
  hero.style.setProperty('--title', title)
  hero.style.setProperty('--title-y', `${(1 - title) * 15}px`)
  heroCopy.inert = fade === 1
  scrollCue.inert = fade === 1
  if (fade === 1 && !platforms.hidden) showPlatforms(false)
}

function measureOpening() {
  opening.classList.toggle('is-animated', !motionPreference.matches)
  const rect = opening.getBoundingClientRect()
  const frame = hero.getBoundingClientRect()
  openingTop = rect.top + scrollY - (parseFloat(getComputedStyle(hero).top) || 0)
  travel = Math.max(1, rect.height - frame.height)
  endRadius = Math.hypot(frame.width / 2, frame.height * 0.69) + 4
  drawOpening()
}

function onOpeningScroll() {
  if (scheduled) return
  scheduled = true
  requestAnimationFrame(drawOpening)
}

measureOpening()
motionPreference.addEventListener('change', measureOpening)
window.addEventListener('resize', measureOpening)
window.addEventListener('scroll', onOpeningScroll, { passive: true })
