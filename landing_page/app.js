const reducedMotion = matchMedia('(prefers-reduced-motion: reduce)')
const finePointer = matchMedia('(hover: hover) and (pointer: fine)')
const saveData = navigator.connection?.saveData === true
const canAnimate = () => !reducedMotion.matches && !document.documentElement.classList.contains('motion-paused')

function observeVisibility(element, callback, threshold = 0) {
  if (!('IntersectionObserver' in window)) return
  const observer = new IntersectionObserver(([entry]) => {
    callback(entry.isIntersecting && entry.intersectionRatio >= threshold)
  }, { threshold })
  observer.observe(element)
}

function setupNavigation() {
  const bar = document.querySelector('.topbar')
  const nav = document.querySelector('.navigation')
  const menu = document.querySelector('.menu')
  const links = [...nav.querySelectorAll('a[href^="#"]'), document.querySelector('.install-link')]
  const localLinks = links.map(link => ({ link, target: document.getElementById(link.hash.slice(1)) }))
    .filter(({ target }) => target)
  localLinks.sort((a, b) => a.target.compareDocumentPosition(b.target) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1)
  const mobile = matchMedia('(max-width: 767px)')

  function setMenu(open, restoreFocus = false) {
    menu.setAttribute('aria-expanded', String(open))
    nav.classList.toggle('open', open)
    if (restoreFocus) menu.focus()
  }

  bar.classList.add('menu-ready')
  menu.hidden = false
  menu.addEventListener('click', () => setMenu(menu.getAttribute('aria-expanded') !== 'true'))
  mobile.addEventListener('change', () => setMenu(false))
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape' && nav.classList.contains('open')) setMenu(false, true)
  })
  nav.addEventListener('click', event => {
    const link = event.target.closest('a')
    if (!link || !mobile.matches || !nav.classList.contains('open')) return
    setMenu(false)
    const target = localLinks.find(item => item.link === link)?.target
    if (target) {
      target.tabIndex = -1
      target.focus({ preventScroll: true })
    } else {
      menu.focus()
    }
  })

  let frame = 0
  function update() {
    frame = 0
    const boundary = bar.offsetHeight + 48
    const end = Math.abs(document.documentElement.scrollHeight - (window.scrollY + window.innerHeight)) <= 2
    const active = (end ? localLinks.at(-1) : localLinks.findLast(({ target }) => target.getBoundingClientRect().top <= boundary))?.link
    bar.classList.toggle('scrolled', window.scrollY > 4)
    for (const link of links) {
      if (link === active) link.setAttribute('aria-current', 'location')
      else link.removeAttribute('aria-current')
    }
    const underline = nav.contains(active ?? null)
    nav.classList.toggle('has-current', underline)
    if (underline) {
      nav.style.setProperty('--nav-offset', active.offsetLeft + 12 + 'px')
      nav.style.setProperty('--nav-width', Math.max(0, active.offsetWidth - 24) + 'px')
    }
  }

  function scheduleUpdate() {
    if (!frame) frame = requestAnimationFrame(update)
  }
  window.addEventListener('scroll', scheduleUpdate, { passive: true })
  window.addEventListener('resize', scheduleUpdate, { passive: true })
  document.fonts?.ready.then(scheduleUpdate)
  if ('ResizeObserver' in window) {
    new ResizeObserver(() => {
      document.documentElement.style.setProperty('--measured-bar-height', bar.offsetHeight + 'px')
      scheduleUpdate()
    }).observe(bar)
  }
  update()
}

function setupMotion() {
  const button = document.querySelector('.motion')
  let paused = false
  try {
    paused = localStorage.getItem('get-hired-pause-motion') === 'true'
  } catch {
    // Motion can still be paused when storage is unavailable.
  }

  function update() {
    document.documentElement.classList.toggle('motion-paused', paused)
    const label = paused ? 'Resume motion' : 'Pause motion'
    button.setAttribute('aria-pressed', String(paused))
    button.setAttribute('aria-label', label)
    button.title = label
    document.dispatchEvent(new Event('site-motion-change'))
  }
  button.hidden = false
  button.addEventListener('click', () => {
    paused = !paused
    try {
      localStorage.setItem('get-hired-pause-motion', String(paused))
    } catch {
      // The current page remembers the setting.
    }
    update()
  })
  reducedMotion.addEventListener('change', update)
  update()

  const field = document.querySelector('.field')
  const pointer = field.querySelector('.field-pointer')
  let frame = 0
  let position
  function reset() {
    if (frame) cancelAnimationFrame(frame)
    frame = 0
    pointer.style.removeProperty('--pointer-x')
    pointer.style.removeProperty('--pointer-y')
  }
  field.addEventListener('pointermove', event => {
    if (!canAnimate() || !finePointer.matches || event.pointerType === 'touch') return
    position = [event.clientX, event.clientY]
    if (frame) return
    frame = requestAnimationFrame(() => {
      frame = 0
      const rect = field.getBoundingClientRect()
      const x = ((position[0] - rect.left) / rect.width - .5) * 40
      const y = ((position[1] - rect.top) / rect.height - .5) * 40
      pointer.style.setProperty('--pointer-x', x + 'px')
      pointer.style.setProperty('--pointer-y', y + 'px')
    })
  }, { passive: true })
  field.addEventListener('pointerleave', reset)
  observeVisibility(field, visible => {
    field.classList.toggle('offscreen', !visible)
    if (!visible) reset()
  })
  document.addEventListener('site-motion-change', reset)
  document.addEventListener('visibilitychange', () => field.classList.toggle('page-hidden', document.hidden))
  finePointer.addEventListener('change', reset)
}

function setupSample() {
  const sample = document.querySelector('.sample')
  const tablist = sample.querySelector('.sample-tabs')
  const tabs = [...tablist.querySelectorAll('button')]
  const panels = [...sample.querySelectorAll('[data-panel]')]
  let lastChange = -Infinity

  function activate(tab, focus = false, animate = true) {
    const animateChange = animate && performance.now() - lastChange > 160
    lastChange = performance.now()
    for (const button of tabs) {
      const active = tab === button
      button.tabIndex = active ? 0 : -1
      button.setAttribute('aria-selected', String(active))
    }
    if (focus) tab.focus({ preventScroll: true })
    for (const panel of panels) {
      const active = panel.id === tab.dataset.view
      panel.inert = !active
      panel.tabIndex = active ? 0 : -1
      panel.setAttribute('aria-hidden', String(!active))
      panel.classList.toggle('instant', !animateChange)
      panel.classList.toggle('active', active)
    }
  }

  tablist.setAttribute('role', 'tablist')
  tablist.setAttribute('aria-label', 'Explore the sample job')
  tabs.forEach(tab => {
    tab.setAttribute('role', 'tab')
    tab.setAttribute('aria-controls', tab.dataset.view)
    tab.addEventListener('click', () => activate(tab))
  })
  panels.forEach(panel => {
    panel.setAttribute('role', 'tabpanel')
    panel.setAttribute('aria-labelledby', panel.id + '-tab')
  })
  tablist.addEventListener('keydown', event => {
    const index = tabs.indexOf(event.target)
    if (index < 0) return
    let destination
    if (event.key === 'ArrowRight') destination = (index + 1) % tabs.length
    else if (event.key === 'ArrowLeft') destination = (index - 1 + tabs.length) % tabs.length
    else if (event.key === 'Home') destination = 0
    else if (event.key === 'End') destination = tabs.length - 1
    else return
    event.preventDefault()
    tabs[destination].focus()
    for (const tab of tabs) tab.tabIndex = tab === tabs[destination] ? 0 : -1
  })
  tablist.addEventListener('focusout', event => {
    if (tablist.contains(event.relatedTarget)) return
    for (const tab of tabs) tab.tabIndex = tab.getAttribute('aria-selected') === 'true' ? 0 : -1
  })
  sample.addEventListener('click', event => {
    const control = event.target.closest('[data-show]')
    const tab = tabs.find(item => item.dataset.view === control?.dataset.show)
    if (!tab) return
    event.preventDefault()
    activate(tab, true)
  })

  function viewHash() {
    const tab = tabs.find(item => '#' + item.dataset.view === location.hash)
    if (tab) activate(tab, false, false)
  }
  activate(tabs[0], false, false)
  sample.classList.add('is-enhanced')
  tablist.hidden = false
  viewHash()
  window.addEventListener('hashchange', viewHash)
}

function setupInstallCommands() {
  const commands = [...document.querySelectorAll('[data-install-command]')]
  const canonical = commands[0].textContent.trim()
  const animated = commands.find(code => code.hasAttribute('data-type'))
  const animationHost = animated.closest('.command')
  const wrapper = document.createElement('span')
  wrapper.className = 'type-wrap'
  const mirror = document.createElement('code')
  mirror.className = 'type-mirror'
  mirror.setAttribute('aria-hidden', 'true')
  animated.before(wrapper)
  wrapper.append(animated, mirror)

  let timer
  let visible = false
  let position = canonical.length
  let deleting = true

  function hasSelection() {
    const selection = window.getSelection()
    return selection && !selection.isCollapsed && (wrapper.contains(selection.anchorNode) || wrapper.contains(selection.focusNode))
  }

  function canType() {
    return visible && canAnimate() && !document.hidden && !hasSelection()
      && !animationHost.matches(':hover, :focus-within')
  }

  function tick() {
    if (!canType()) return restart()
    position += deleting ? -1 : 1
    mirror.textContent = canonical.slice(0, position)
    wrapper.classList.add('typing')
    if (position === canonical.length || position === 0) {
      deleting = position === canonical.length
      timer = setTimeout(tick, deleting ? 4000 : 320)
    } else {
      timer = setTimeout(tick, deleting ? 32 : 62)
    }
  }

  function restart() {
    clearTimeout(timer)
    position = canonical.length
    deleting = true
    wrapper.classList.remove('typing')
    if (canType()) timer = setTimeout(tick, 4000)
  }

  observeVisibility(animationHost, intersecting => {
    visible = intersecting
    restart()
  })
  for (const event of ['pointerenter', 'pointerleave', 'focusin', 'focusout', 'pointerdown']) {
    animationHost.addEventListener(event, () => queueMicrotask(restart))
  }
  for (const event of ['selectionchange', 'visibilitychange', 'site-motion-change']) {
    document.addEventListener(event, restart)
  }

  commands.forEach(code => {
    // The duplicated HTML remains useful with JavaScript disabled.
    code.textContent = canonical
    const host = code.closest('.command')
    const copy = host.querySelector('.copy')
    const status = host.querySelector('.copy-result')
    let resetTimer
    copy.hidden = false
    copy.addEventListener('click', async () => {
      clearTimeout(resetTimer)
      restart()
      try {
        await navigator.clipboard.writeText(canonical)
        copy.textContent = 'Copied'
        status.textContent = 'Command copied'
        resetTimer = setTimeout(() => {
          copy.textContent = 'Copy'
          status.textContent = ''
        }, 2000)
      } catch {
        copy.textContent = 'Copy'
        const selection = window.getSelection()
        if (selection) {
          const range = document.createRange()
          range.selectNodeContents(code)
          selection.removeAllRanges()
          selection.addRange(range)
        }
        status.textContent = 'Select the command and copy it manually.'
      }
    })
  })
}

function setupVideo() {
  const video = document.getElementById('demo-player')
  const overlay = document.querySelector('.video-start')
  const chapters = document.querySelector('.demo-chapters')
  const chapterButtons = [...chapters.querySelectorAll('[data-chapter]')]
  const summaries = [...document.querySelectorAll('#transcript li span')]
  const summary = chapters.querySelector('.current-chapter')
  let visible = false
  let pausedByUser = false
  let explicit = false
  let programmaticPause = false
  let blocked = false
  let failed = false
  let requestedSeek = null
  let activeChapter = -1
  let playRequest = 0

  function ensureSource() {
    if (!video.hasAttribute('src')) video.src = video.dataset.src
  }

  function updateChapter() {
    const time = requestedSeek ?? video.currentTime
    const index = Math.max(0, chapterButtons.findLastIndex(button => Number(button.dataset.chapter) <= time))
    if (index === activeChapter) return
    activeChapter = index
    chapterButtons.forEach((button, i) => {
      if (i === index) button.setAttribute('aria-current', 'true')
      else button.removeAttribute('aria-current')
    })
    summary.textContent = summaries[index].textContent
  }

  function pause() {
    if (video.paused) return
    programmaticPause = true
    playRequest += 1
    video.pause()
  }

  async function play() {
    if (failed || !video.paused) return
    ensureSource()
    const request = ++playRequest
    try {
      await video.play()
    } catch (error) {
      if (request !== playRequest || failed || error.name === 'AbortError') return
      blocked = true
      overlay.hidden = false
    }
  }

  function syncPlayback() {
    video.loop = canAnimate()
    if (document.hidden || !visible) {
      explicit = false
      pause()
      return
    }
    if (!canAnimate() || saveData) {
      if (!explicit) pause()
      return
    }
    if (!pausedByUser && !blocked) play()
  }

  function startExplicit(focus = false) {
    if (failed) {
      if (focus) document.querySelector('#video-status a').focus()
      return
    }
    pausedByUser = false
    explicit = true
    blocked = false
    video.loop = canAnimate()
    play()
    if (focus) video.focus({ preventScroll: true })
  }

  function seek(seconds) {
    if (failed) return
    if (video.readyState < HTMLMediaElement.HAVE_METADATA) {
      requestedSeek = seconds
      pausedByUser = true
      ensureSource()
    } else {
      video.currentTime = seconds
    }
    updateChapter()
  }

  video.addEventListener('loadedmetadata', () => {
    if (requestedSeek === null) return
    video.currentTime = requestedSeek
    requestedSeek = null
    updateChapter()
  })
  video.addEventListener('timeupdate', updateChapter)
  video.addEventListener('seeked', updateChapter)
  video.addEventListener('play', () => {
    pausedByUser = false
    overlay.hidden = true
  })
  video.addEventListener('pause', () => {
    if (!programmaticPause) {
      pausedByUser = true
      explicit = false
    }
    programmaticPause = false
  })
  video.addEventListener('error', () => {
    failed = true
    overlay.hidden = true
    chapters.hidden = true
    video.controls = false
    document.getElementById('video-status').hidden = false
  })
  overlay.hidden = false
  chapters.hidden = false
  overlay.addEventListener('click', () => startExplicit(true))
  document.querySelector('.watch-link').addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    startExplicit(true)
  })
  document.querySelector('.restart').addEventListener('click', () => seek(0))
  chapterButtons.forEach(button => button.addEventListener('click', () => seek(Number(button.dataset.chapter))))
  observeVisibility(video, intersecting => {
    visible = intersecting
    syncPlayback()
  }, .5)
  document.addEventListener('visibilitychange', syncPlayback)
  document.addEventListener('site-motion-change', () => {
    explicit = false
    syncPlayback()
  })
  video.loop = canAnimate()
  updateChapter()
}

function openLinkedDetails() {
  const id = location.hash.slice(1)
  const target = document.getElementById(id)
  if (target instanceof HTMLDetailsElement && !target.open) {
    target.open = true
    requestAnimationFrame(() => target.scrollIntoView({ block: 'start' }))
  }
}

setupNavigation()
setupMotion()
setupSample()
setupInstallCommands()
setupVideo()
openLinkedDetails()
window.addEventListener('hashchange', openLinkedDetails)
