// Manette (DualSense / DualShock / Xbox, mapping « standard » du navigateur) :
// croix directionnelle ou stick gauche = déplacer la sélection, ✕ = valider, ○ = retour,
// □ = remettre le réglage sur Auto, △ = page Jouer, L1/R1 = page précédente/suivante,
// L2/R2 = sous-onglet précédent/suivant, Options = Jouer/Arrêter, stick droit = défiler.

const FOCUSABLE =
  '.nav-item, .zh-mode, .seg-btn, .btn, .link-btn, .underline-tab, .filter-pill, .zh-theme, .fact-item.clickable, select.select-native, label.switch, .zh-input, input.input, .zh-textarea, .notice-close, .foot-status'

let current: HTMLElement | null = null
let lastSig = ''
let wantPaneUntil = 0 // after a page change, the selection goes to the page's first control
let padSeen = false
let picker: { el: HTMLElement; select: HTMLSelectElement; index: number } | null = null
const held = new Map<string, number>() // action -> time of next repeat
const prevButtons: boolean[] = []

function visible(e: HTMLElement): boolean {
  if (e.closest('[hidden]')) return false
  if ((e as HTMLButtonElement).disabled) return false
  const r = e.getBoundingClientRect()
  if (r.width < 2 || r.height < 2) return false
  const st = getComputedStyle(e)
  return st.visibility !== 'hidden' && st.display !== 'none'
}

function candidates(): HTMLElement[] {
  const scope = picker ? picker.el : document
  return [...scope.querySelectorAll<HTMLElement>(picker ? '.zh-pick-item' : FOCUSABLE)].filter(e => !e.classList.contains('revert-btn') && visible(e))
}

function signature(e: HTMLElement): string {
  const d = e.dataset
  const parts = [e.tagName, e.id, d.tab, d.action, d.path, d.name, d.segKey, d.segValue, d.selKey, d.gtab, d.themePick, d.revert]
  const sw = e.querySelector<HTMLInputElement>('input[data-sw-key]')
  if (sw) parts.push(sw.dataset.swKey)
  return parts.map(p => p ?? '').join('|')
}

function setFocus(e: HTMLElement | null, scroll = true): void {
  current?.classList.remove('pad-focus')
  current = e
  if (!e) return
  e.classList.add('pad-focus')
  lastSig = signature(e)
  if (scroll) e.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'smooth' })
}

function ensureFocus(): HTMLElement | null {
  if (current && document.contains(current) && visible(current)) return current
  const list = candidates()
  const again = lastSig ? list.find(e => signature(e) === lastSig) : undefined
  const first =
    again ??
    list.find(e => e.id === 'hero-play') ??
    list.find(e => e.closest('#pane') && !/INPUT|TEXTAREA/.test(e.tagName)) ??
    list.find(e => e.classList.contains('nav-item') && e.getAttribute('aria-selected') === 'true') ??
    list[0] ??
    null
  setFocus(first, true)
  return first
}

type Dir = 'up' | 'down' | 'left' | 'right'

function move(dir: Dir): void {
  const from = ensureFocus()
  if (!from) return
  const a = from.getBoundingClientRect()
  const ax = a.left + a.width / 2
  const ay = a.top + a.height / 2
  let best: HTMLElement | null = null
  let bestScore = Infinity
  for (const c of candidates()) {
    if (c === from || c.contains(from) || from.contains(c)) continue
    const b = c.getBoundingClientRect()
    const bx = b.left + b.width / 2
    const by = b.top + b.height / 2
    const dx = bx - ax
    const dy = by - ay
    let main: number
    let side: number
    if (dir === 'down') {
      if (b.top < a.bottom - 4 && dy <= 6) continue
      main = Math.max(0, b.top - a.bottom) + Math.max(0, dy) * 0.1
      side = Math.abs(dx) - (a.width + b.width) / 4
    } else if (dir === 'up') {
      if (b.bottom > a.top + 4 && dy >= -6) continue
      main = Math.max(0, a.top - b.bottom) + Math.max(0, -dy) * 0.1
      side = Math.abs(dx) - (a.width + b.width) / 4
    } else if (dir === 'right') {
      if (b.left < a.right - 4 && dx <= 6) continue
      main = Math.max(0, b.left - a.right)
      side = Math.abs(dy) - (a.height + b.height) / 4
    } else {
      if (b.right > a.left + 4 && dx >= -6) continue
      main = Math.max(0, a.left - b.right)
      side = Math.abs(dy) - (a.height + b.height) / 4
    }
    // Up and down stay on the same side (menu on the left, page on the right).
    const region = (e: HTMLElement): string => (e.closest('.rail') ? 'rail' : e.closest('.actionbar') ? 'foot' : 'main')
    const cross = (dir === 'up' || dir === 'down') && region(from) !== region(c) ? 5000 : 0
    const vertical = dir === 'up' || dir === 'down'
    const score = (vertical ? main * 3 + Math.max(0, side) : main + Math.max(0, side) * 3) + cross
    if (score < bestScore) {
      bestScore = score
      best = c
    }
  }
  if (best) setFocus(best)
}

// ---- choix dans une liste (les <select> ne s'ouvrent pas à la manette)

function openPicker(select: HTMLSelectElement): void {
  const label = select.closest('.setting-row, .quick-item')?.querySelector('.setting-label, .quick-label')?.textContent ?? ''
  const el = document.createElement('div')
  el.className = 'zh-pick-backdrop'
  el.innerHTML = `<div class="zh-pick" role="listbox">
      <div class="zh-pick-title">${label.replace(/[<>&]/g, '')}</div>
      <div class="zh-pick-list">${[...select.options]
        .map((o, i) => `<button type="button" class="zh-pick-item${o.selected ? ' is-selected' : ''}" data-pick="${i}">${o.text.replace(/[<>&]/g, '')}</button>`)
        .join('')}</div>
      <div class="zh-pick-foot"><span class="pad-glyph cross">✕</span> Choisir <span class="pad-glyph circle">○</span> Annuler</div>
    </div>`
  document.body.append(el)
  picker = { el, select, index: select.selectedIndex }
  el.addEventListener('click', ev => {
    const b = (ev.target as HTMLElement).closest<HTMLElement>('[data-pick]')
    if (b) choose(+b.dataset.pick!)
    else if (ev.target === el) closePicker()
  })
  const items = el.querySelectorAll<HTMLElement>('.zh-pick-item')
  const back = current
  setFocus(items[Math.max(0, select.selectedIndex)] ?? items[0])
  ;(el as unknown as { back: HTMLElement | null }).back = back
}

function closePicker(): void {
  if (!picker) return
  const back = (picker.el as unknown as { back: HTMLElement | null }).back
  picker.el.remove()
  picker = null
  setFocus(back && document.contains(back) ? back : null)
}

function choose(i: number): void {
  if (!picker) return
  const s = picker.select
  closePicker()
  if (s.selectedIndex !== i) {
    s.selectedIndex = i
    s.dispatchEvent(new Event('change', { bubbles: true }))
  }
}

// ---- actions

function activate(): void {
  const e = ensureFocus()
  if (!e) return
  if (picker) {
    choose(+(e.dataset.pick ?? 0))
    return
  }
  if (e instanceof HTMLSelectElement) {
    openPicker(e)
    return
  }
  if (e.classList.contains('switch')) {
    e.querySelector<HTMLInputElement>('input')?.click()
    return
  }
  if (e instanceof HTMLInputElement || e instanceof HTMLTextAreaElement) {
    e.focus()
    return
  }
  const nav = e.classList.contains('nav-item')
  e.click()
  rumble(0.15, 40)
  if (nav) {
    lastSig = ''
    wantPaneUntil = performance.now() + 2000
    window.setTimeout(focusPane, 80)
  }
}

function back(): void {
  if (picker) return closePicker()
  const active = document.activeElement as HTMLElement | null
  if (active && /INPUT|TEXTAREA|SELECT/.test(active.tagName)) {
    active.blur()
    return
  }
  const close = document.querySelector<HTMLElement>('#notice:not([hidden]) .notice-close')
  if (close) return close.click()
  // Retour : depuis le contenu, on remonte dans le menu de gauche.
  if (current && !current.classList.contains('nav-item')) {
    setFocus(document.querySelector<HTMLElement>('.nav-item[aria-selected="true"]'))
  }
}

function cycle(selector: string, step: number): void {
  const items = [...document.querySelectorAll<HTMLElement>(selector)].filter(visible)
  if (!items.length) return
  const i = items.findIndex(e => e.getAttribute('aria-selected') === 'true')
  const next = items[(i + step + items.length) % items.length]
  next.click()
  rumble(0.1, 30)
  lastSig = ''
  setFocus(null, false)
  wantPaneUntil = performance.now() + 2000
  window.setTimeout(focusPane, 80)
}

function focusPane(): void {
  const first = candidates().find(e => e.closest('#pane') && !/INPUT|TEXTAREA/.test(e.tagName))
  if (first) {
    setFocus(first)
    first.closest('#canvas')?.scrollTo({ top: 0 })
  }
}

function revert(): void {
  const row = current?.closest('.setting-row')
  row?.querySelector<HTMLButtonElement>('.revert-btn:not([disabled])')?.click()
}

function scrollBy(dy: number): void {
  const target = document.querySelector<HTMLElement>('.canvas.is-console #log-console') ?? document.getElementById('canvas')
  target?.scrollBy({ top: dy })
}

function rumble(strength: number, ms: number): void {
  const pad = [...navigator.getGamepads()].find(Boolean) as (Gamepad & { vibrationActuator?: { playEffect?: (t: string, p: object) => Promise<unknown> } }) | undefined
  void pad?.vibrationActuator?.playEffect?.('dual-rumble', { duration: ms, weakMagnitude: strength, strongMagnitude: strength / 2 })?.catch(() => undefined)
}

// ---- lecture de la manette

function repeat(name: string, pressed: boolean, now: number, fn: () => void, first = 380, next = 120): void {
  if (!pressed) {
    held.delete(name)
    return
  }
  const t = held.get(name)
  if (t === undefined) {
    held.set(name, now + first)
    fn()
  } else if (now >= t) {
    held.set(name, now + next)
    fn()
  }
}

function showHints(on: boolean): void {
  document.documentElement.classList.toggle('pad-mode', on)
}

function tick(now: number): void {
  const pads = [...navigator.getGamepads()].filter((p): p is Gamepad => !!p && p.connected)
  const pad = pads[0]
  if (pad && document.hasFocus()) {
    if (!padSeen) {
      padSeen = true
      showHints(true)
    }
    const b = (i: number): boolean => !!pad.buttons[i]?.pressed || (pad.buttons[i]?.value ?? 0) > 0.5
    const lx = pad.axes[0] ?? 0
    const ly = pad.axes[1] ?? 0
    const ry = pad.axes[3] ?? 0
    const any = pad.buttons.some(x => x.pressed) || Math.abs(lx) > 0.5 || Math.abs(ly) > 0.5
    if (any && !current) ensureFocus()
    repeat('up', b(12) || ly < -0.55, now, () => move('up'))
    repeat('down', b(13) || ly > 0.55, now, () => move('down'))
    repeat('left', b(14) || lx < -0.55, now, () => move('left'))
    repeat('right', b(15) || lx > 0.55, now, () => move('right'))
    const press = (i: number, fn: () => void): void => {
      const p = b(i)
      if (p && !prevButtons[i]) fn()
      prevButtons[i] = p
    }
    press(0, activate)
    press(1, back)
    press(2, revert)
    press(3, () => document.querySelector<HTMLElement>('.nav-item[data-tab="play"]')?.click())
    press(4, () => cycle('.nav-item', -1))
    press(5, () => cycle('.nav-item', 1))
    press(6, () => cycle('.underline-tab', -1))
    press(7, () => cycle('.underline-tab', 1))
    press(9, () => {
      // Lance seulement : Options n'arrête jamais une partie en cours.
      const play = document.getElementById('foot-play')
      if (!play || play.classList.contains('is-stop')) return
      play.click()
      rumble(0.6, 120)
    })
    if (Math.abs(ry) > 0.2) scrollBy(ry * 22)
  } else if (!pad && padSeen) {
    padSeen = false
    showHints(false)
    setFocus(null, false)
  }
  requestAnimationFrame(tick)
}

export function initGamepad(): void {
  // La souris reprend la main : le cadre de sélection disparaît dès qu'on clique.
  document.addEventListener('mousedown', () => setFocus(null, false), true)
  // Après un nouveau rendu de la page, la sélection revient sur le même élément.
  new MutationObserver(() => {
    if (wantPaneUntil > performance.now()) {
      if (!current || !current.closest('#pane') || !document.contains(current)) focusPane()
      return
    }
    if (current && !document.contains(current)) {
      current = null
      if (padSeen) ensureFocus()
    }
  }).observe(document.body, { childList: true, subtree: true })
  window.addEventListener('gamepadconnected', () => {
    padSeen = true
    showHints(true)
  })
  requestAnimationFrame(tick)
}
