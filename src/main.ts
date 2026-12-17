// Koro Zephyr launcher. Pages: Jouer, Graphismes, Moteur, Sauvegardes, Sessions, Console, Réglages.
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open } from '@tauri-apps/plugin-dialog'
import { call, inTauri, initApi, on } from './api'
import { initGamepad } from './gamepad'
import { icons } from './icons'
import {
  applyProfile,
  keyValues,
  parseEnv,
  parseOptions,
  parseSettings,
  setEnv,
  setOption,
  setValue,
  type IniOption,
} from './ini'
import { emptyLive, ingest, median, parseSession, type LiveMetrics, type Session } from './logs'
import './theme.css'
import './style.css'
import './shell.css'
import './zephyr.css'

// ---------------------------------------------------------------- types & state

interface Config {
  larpRoot: string
  exe: string
  console: string
  intro: boolean
  theme: string
  autoBackup: boolean
  keepAutoBackups: number
  minimizeOnPlay: boolean
  uiScale: number
  mode: 'laptop' | 'desktop'
  budgetLaptop: string
  budgetDesktop: string
}
interface Bootstrap {
  version: string
  base: string
  config: Config
  firstRun: boolean
}
interface Entry {
  name: string
  path: string
  isDir: boolean
  size: number
  mtimeMs: number
}
interface GameStatus {
  running: boolean
  pid: number | null
  started: number
  exe: string
  exitCode: number | null
}

type Tab = 'play' | 'graphics' | 'engine' | 'saves' | 'sessions' | 'console' | 'launcher'

const TABS: { id: Tab; label: string; icon: string }[] = [
  { id: 'play', label: 'Jouer', icon: icons.play },
  { id: 'graphics', label: 'Graphismes', icon: icons.settings },
  { id: 'engine', label: 'Moteur', icon: icons.runtimes },
  { id: 'saves', label: 'Sauvegardes', icon: icons.shieldCheck },
  { id: 'sessions', label: 'Sessions', icon: icons.guide },
  { id: 'console', label: 'Console', icon: icons.console },
  { id: 'launcher', label: 'Réglages', icon: icons.palette },
]

let boot: Bootstrap
let config: Config
let tab: Tab = 'play'
let gTab: 'essentials' | 'quality' | 'distance' | 'advanced' | 'profiles' = 'essentials'
let gSearch = ''
let status: GameStatus = { running: false, pid: null, started: 0, exe: '', exitCode: null }
let foreign = false // larp runs, started by another launcher
let live: LiveMetrics = emptyLive()
let settingsText: string | null = null
let options: IniOption[] = []
let optionsText = ''
let envText = ''
let gameDir = ''
let exes: Entry[] = []
let shaderSets: Entry[] = []
let sessions: Session[] | null = null
let crashes: { when: number; text: string }[] = []
let saveBackups: Entry[] = []
let autoBackups: Entry[] = []
let profiles: Entry[] = []
let settingsHistory: Entry[] = []
let savesInfo: { size: number; newest: number; slots: number } | null = null
let logLines: string[] = []
let logFilter = ''
let autoScroll = true
let busy = false
let notice: { text: string; error: boolean } | null = null
let noticeTimer = 0

const app = document.querySelector<HTMLDivElement>('#app')!

// ---------------------------------------------------------------- helpers

const esc = (v: unknown): string =>
  String(v ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!)
const join = (...p: string[]): string => p.filter(Boolean).join('\\').replace(/\\\\+/g, '\\')
const el = <T extends HTMLElement = HTMLElement>(id: string): T | null => document.getElementById(id) as T | null
const root = (): string => config.larpRoot
const bin = (): string => join(root(), 'bin')
const titleDir = (): string => join(root(), 'data', '7952987A')
const settingsPath = (): string => join(titleDir(), 'settings.ini')
const envPath = (): string => join(bin(), 'koro.env')
const optionsPath = (): string => join(root(), 'options.ini')
const logsDir = (): string => join(root(), 'logs')
const baseName = (p: string): string => p.split(/[\\/]/).filter(Boolean).pop() ?? p

function fmtBytes(n: number): string {
  if (n < 1024) return `${n} o`
  if (n < 1024 ** 2) return `${(n / 1024).toFixed(0)} Ko`
  if (n < 1024 ** 3) return `${(n / 1024 ** 2).toFixed(1)} Mo`
  return `${(n / 1024 ** 3).toFixed(2)} Go`
}
function fmtDate(ms: number): string {
  if (!ms) return '—'
  const d = new Date(ms)
  return d.toLocaleDateString('fr-FR', { day: 'numeric', month: 'short' }) + ' · ' + d.toLocaleTimeString('fr-FR', { hour: '2-digit', minute: '2-digit' })
}
function fmtDur(ms: number): string {
  const m = Math.max(0, Math.round(ms / 60000))
  return m >= 60 ? `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, '0')}` : `${m} min`
}
function clock(sec: number): string {
  const h = Math.floor(sec / 3600)
  const m = Math.floor((sec % 3600) / 60)
  const s = sec % 60
  return (h ? `${h}:` : '') + `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`
}
const fx = (n: number | null, d = 1): string => (n === null || Number.isNaN(n) ? '—' : n.toFixed(d))

function setNotice(text: unknown, error = false): void {
  notice = { text: String(text), error }
  renderNotice()
  window.clearTimeout(noticeTimer)
  if (!error) noticeTimer = window.setTimeout(() => ((notice = null), renderNotice()), 5000)
}
function renderNotice(): void {
  const host = el('notice')
  if (!host) return
  if (!notice) {
    host.hidden = true
    return
  }
  host.hidden = false
  host.classList.toggle('error', notice.error)
  host.innerHTML = `<div class="notice-body"><span>${esc(notice.text)}</span></div>
    <button type="button" class="notice-close" data-action="dismiss-notice" aria-label="Fermer">${icons.close}</button>`
}

async function guard<T>(fn: () => Promise<T>): Promise<T | undefined> {
  try {
    return await fn()
  } catch (e) {
    setNotice(e, true)
    return undefined
  }
}

// ---------------------------------------------------------------- French labels

const FR: Record<string, [string, string?]> = {
  language: ['Langue du menu F10', 'Langue du menu et de l’overlay de larp.'],
  resolution: ['Résolution', 'Taille de sortie du jeu. Prise en compte au prochain lancement.'],
  frame_rate: ['Limite d’images/s', 'Écrit dans options.ini : c’est elle que le lancement utilise.'],
  upscaler: ['Upscaler', 'Ce qui agrandit l’image. Sur ta RX 6700S : FSR.'],
  upscaler_mode: ['Mode de l’upscaler', 'Taille de rendu. Équilibré = 58 % de chaque côté, Performance = 50 %.'],
  upscaler_sharpening: ['Netteté', 'Netteté ajoutée après l’upscaler.'],
  hud_placement: ['Position du HUD', 'Placement du radar sur un écran ultra-large.'],
  hud_scale: ['Taille du HUD', 'Taille du radar.'],
  exposure: ['Exposition (EV)', 'Luminosité de l’image finale, en direct.'],
  frame_generation: ['Génération d’images', 'Images créées entre deux vraies images. Plus il y en a, plus la carte travaille.'],
  frame_generator: ['Générateur d’images', 'MVFG va jusqu’à 6×, FSR fait 2× seulement.'],
  reflex: ['NVIDIA Reflex', 'Cartes NVIDIA seulement.'],
  antilag2: ['AMD Anti-Lag 2', 'Réduit la latence. Se coupe tout seul avec la génération d’images.'],
  texture_detail: ['Détail des textures', 'Un ou deux niveaux plus grossiers : économise beaucoup de mémoire vidéo.'],
  nvapi_cvv: ['NVAPI CVV', 'Cartes NVIDIA seulement.'],
  first_person: ['Vue à la première personne', ''],
  scaling_mode: ['Échelle de rendu du jeu', 'L’échelle propre au jeu (sans FSR).'],
  taa: ['Anti-crénelage temporel', ''],
  motion_blur: ['Flou de mouvement', ''],
  motion_blur_limit: ['Limite du flou', ''],
  motion_blur_scale: ['Intensité du flou', 'Facteur sur la longueur du flou (1 = celui du jeu).'],
  gamma: ['Gamma', ''],
  sync_interval: ['Intervalle de synchro', 'Nombre de rafraîchissements par image demandés par le jeu.'],
  desired_fps: ['Images/s souhaitées', 'Valeur que le jeu garde à côté de la limite.'],
  directional_shadow_quality: ['Ombres du soleil'],
  global_illumination_quality: ['Illumination globale'],
  graphics_quality_preset: ['Préréglage du jeu'],
  lighting_quality: ['Éclairage'],
  local_shadow_quality: ['Ombres locales'],
  mirror_quality: ['Miroirs'],
  particle_quality: ['Particules'],
  reflection_quality: ['Réflexions'],
  subsurface_scatter_quality: ['Diffusion sous la peau'],
  tessellation: ['Tessellation'],
  texture_quality: ['Qualité des textures'],
  volumetrics_quality: ['Effets volumétriques'],
  water_quality: ['Qualité de l’eau'],
  async_compute_enabled: ['Calcul asynchrone'],
  alpha_transmission: ['Lumière à travers les surfaces fines'],
  bvh_quality: ['Structure du ray tracing'],
  damage_models_enabled: ['Modèles de dégâts'],
  decal_quality: ['Décalcomanies (traces, salissures)'],
  deepsurface_quality: ['Surfaces profondes (boue, sable)'],
  fur_display_quality: ['Fourrure'],
  grass_lod: ['Distance de l’herbe'],
  hair_gpu_memory_budget: ['Mémoire des cheveux'],
  hair_simulation_quality: ['Simulation des cheveux'],
  object_detail_distance: ['Distance de détail des objets'],
  texture_distance_all: ['Distance des textures (toutes)'],
  texture_distance_buildings: ['Distance des textures : bâtiments'],
  texture_distance_objects: ['Distance des textures : objets'],
  texture_distance_hd_models: ['Distance des textures : modèles HD'],
  texture_streaming_quality: ['Qualité du streaming des textures'],
  texture_upgrades_a_frame: ['Améliorations de textures par image'],
  people_texture_limit: ['Textures des personnages'],
  vehicle_texture_limit: ['Textures des véhicules'],
  weapon_texture_limit: ['Textures des armes'],
  vehicle_lod_bias: ['Détail des véhicules'],
  vehicle_hd_count: ['Véhicules en haute définition'],
  rt_directional_shadows: ['Ombres du soleil en ray tracing'],
  rt_local_shadows: ['Ombres locales en ray tracing'],
  rt_dynamic_shadows: ['Ombres mobiles en ray tracing'],
  rt_lod_light_shadows: ['Lumières lointaines en ray tracing'],
  shadow_grass_shadows: ['Ombres de l’herbe'],
  shadow_long_shadows: ['Ombres longues'],
  shadow_particle_shadows: ['Ombres des particules'],
  shadow_soft_shadows: ['Ombres douces'],
  tree_quality: ['Arbres'],
  tree_tessellation_enabled: ['Tessellation des arbres'],
  imposter_quality: ['Objets lointains simplifiés'],
  water_lighting_quality: ['Éclairage de l’eau'],
  water_reflection_ssr: ['Réflexions de l’eau (écran)'],
  water_simulation_quality: ['Simulation de l’eau'],
  water_tessellation_quality: ['Tessellation de l’eau'],
  vrs_enabled: ['Ombrage à taux variable (VRS)'],
  timecycle_quality: ['Cycle jour/nuit'],
  texture_level_bias: ['Biais du niveau des textures'],
  small_cull_threshold: ['Masquage des petits objets'],
  pipeline_cache_dir: ['Dossier du cache des pipelines'],
  keep_graphics_pipelines: ['Garder les pipelines en RAM', 'Seulement avec 64 Go de RAM ou plus.'],
}

const VALUE_FR: Record<string, string> = {
  default: 'Auto',
  off: 'Non',
  on: 'Oui',
  low: 'Bas',
  medium: 'Moyen',
  high: 'Élevé',
  ultra: 'Ultra',
  native: 'Natif',
  'ultra quality': 'Ultra qualité',
  quality: 'Qualité',
  balanced: 'Équilibré',
  performance: 'Performance',
  'ultra performance': 'Ultra perf.',
  full: 'Complet',
  '1 level down': '−1 niveau',
  '2 levels down': '−2 niveaux',
  centered: 'Centré',
  'screen edges': 'Bords',
  fsr: 'FSR',
  dlss: 'DLSS',
  mvfg: 'MVFG',
  dittosr: 'DittoSR',
  ditto: 'Ditto',
  boost: 'Boost',
}
const vLabel = (v: string): string => VALUE_FR[v] ?? (/^\d+x\d+$/.test(v) ? v.replace('x', '×') : v)

function groupOf(o: IniOption): 'essentials' | 'quality' | 'distance' | 'advanced' {
  const k = o.key
  if (ESSENTIAL_KEYS.includes(k)) return 'essentials'
  if (/distance|lod|texture|streaming|limit|vehicle|cull|decoration|upgrades/.test(k)) return 'distance'
  if (/quality|shadow|rt_|tessellation|tree|water|volumetric|alpha|bvh|decal|imposter|pom|fur|hair|ssr|damage/.test(k)) return 'quality'
  return 'advanced'
}
const ESSENTIAL_KEYS = [
  'resolution',
  'frame_rate',
  'upscaler',
  'upscaler_mode',
  'upscaler_sharpening',
  'frame_generation',
  'frame_generator',
  'antilag2',
  'texture_detail',
  'motion_blur',
  'motion_blur_scale',
  'exposure',
  'hud_scale',
  'first_person',
  'language',
]

// ---------------------------------------------------------------- loading

async function loadFiles(): Promise<void> {
  settingsText = await call<string | null>('read_text', { path: settingsPath() })
  options = settingsText ? parseSettings(settingsText) : []
  optionsText = (await call<string | null>('read_text', { path: optionsPath() })) ?? ''
  envText = (await call<string | null>('read_text', { path: envPath() })) ?? ''
  gameDir = ((await call<string | null>('read_text', { path: join(root(), 'game-dir.txt') })) ?? '').split(/\r?\n/)[0].trim()
  const binList = await call<Entry[]>('list_dir', { path: bin() })
  exes = binList.filter(e => !e.isDir && /^larp.*\.exe$/i.test(e.name)).sort((a, b) => (a.name === 'larp.exe' ? -1 : b.name === 'larp.exe' ? 1 : b.mtimeMs - a.mtimeMs))
  shaderSets = binList.filter(e => e.isDir && /^shader-replace/i.test(e.name))
}

async function loadSaves(): Promise<void> {
  const saves = join(titleDir(), 'saves')
  const size = await call<number>('folder_size', { path: saves })
  const top = await call<Entry[]>('list_dir', { path: saves })
  let newest = 0
  let slots = 0
  // saves\<user>\<title guid>\<slot>\...: the newest slot folder dates the last save.
  for (const user of top.filter(e => e.isDir)) {
    for (const guid of (await call<Entry[]>('list_dir', { path: user.path })).filter(e => e.isDir)) {
      for (const slot of (await call<Entry[]>('list_dir', { path: guid.path })).filter(e => e.isDir)) {
        slots++
        for (const v of await call<Entry[]>('list_dir', { path: slot.path })) newest = Math.max(newest, v.mtimeMs)
        newest = Math.max(newest, slot.mtimeMs)
      }
    }
  }
  savesInfo = { size, newest, slots }
  const sort = (l: Entry[]): Entry[] => l.filter(e => e.name.endsWith('.zip')).sort((a, b) => b.mtimeMs - a.mtimeMs)
  saveBackups = sort(await call<Entry[]>('list_dir', { path: join(boot.base, 'backups', 'saves') }))
  autoBackups = sort(await call<Entry[]>('list_dir', { path: join(boot.base, 'backups', 'saves-auto') }))
}

async function loadProfiles(): Promise<void> {
  profiles = (await call<Entry[]>('list_dir', { path: join(boot.base, 'profiles') })).filter(e => e.name.endsWith('.ini'))
  settingsHistory = (await call<Entry[]>('list_dir', { path: join(boot.base, 'backups', 'settings') }))
    .filter(e => e.name.endsWith('.ini'))
    .sort((a, b) => b.mtimeMs - a.mtimeMs)
}

async function loadSessions(): Promise<void> {
  const out: Session[] = []
  for (const name of ['play.log', 'play.prev1.log', 'play.prev2.log', 'play.prev3.log']) {
    const a = (await call<string | null>('read_text', { path: join(logsDir(), name) })) ?? ''
    const b = (await call<string | null>('read_text', { path: join(logsDir(), name + '.err') })) ?? ''
    if (!a && !b) continue
    const s = parseSession(name, a + '\n' + b)
    if (s.start) out.push(s)
  }
  out.sort((x, y) => (y.start ?? 0) - (x.start ?? 0))
  sessions = out
  const c = (await call<string | null>('read_text', { path: join(titleDir(), 'crashes.log') })) ?? ''
  crashes = []
  const re = /unix time (\d+), process \d+\r?\n([^\r\n]+)/g
  let m: RegExpExecArray | null
  while ((m = re.exec(c))) crashes.push({ when: +m[1] * 1000, text: m[2].replace(/^larp:\s*/, '') })
  crashes.reverse()
}

// ---------------------------------------------------------------- writing

async function writeSettings(next: string, label = 'Réglage enregistré'): Promise<void> {
  await call('write_text', { path: settingsPath(), text: next, backup: 'settings' })
  settingsText = next
  options = parseSettings(next)
  setNotice(label)
}

async function setSetting(key: string, value: string): Promise<void> {
  if (key === 'frame_rate') return setOpt('frame_rate', value)
  // Re-read so a change made in the game's F10 menu is not lost.
  const fresh = (await call<string | null>('read_text', { path: settingsPath() })) ?? settingsText
  if (fresh === null) return setNotice('settings.ini introuvable : lance le jeu une fois.', true)
  await writeSettings(setValue(fresh, key, value), `${(FR[key]?.[0] ?? key)} : ${vLabel(value)}`)
  if (status.running && /Takes effect at the next start/.test(options.find(o => o.key === key)?.when ?? '')) {
    setNotice('Enregistré : pris en compte au prochain lancement.')
  }
}

async function setOpt(key: string, value: string): Promise<void> {
  if (key === 'stream_budget') {
    if (config.mode === 'desktop') config.budgetDesktop = value
    else config.budgetLaptop = value
    await saveConfig()
  }
  const next = setOption(optionsText || '; options.ini\n', key, value)
  await call('write_text', { path: optionsPath(), text: next, backup: 'options' })
  optionsText = next
  setNotice(key === 'frame_rate' ? `Limite d’images/s : ${value} (au prochain lancement)` : 'options.ini enregistré')
}

async function setEnvValue(name: string, value: string | null): Promise<void> {
  const fresh = (await call<string | null>('read_text', { path: envPath() })) ?? envText
  const next = setEnv(fresh, name, value)
  await call('write_text', { path: envPath(), text: next, backup: 'env' })
  envText = next
  setNotice('koro.env enregistré : pris en compte au prochain lancement')
}

async function saveConfig(): Promise<void> {
  await call('save_config', { config })
}

// ---------------------------------------------------------------- modes (PC portable / Bureau)

type Mode = 'laptop' | 'desktop'
const MODES: Record<Mode, { name: string; icon: string; desc: string }> = {
  laptop: {
    name: 'PC portable',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="16" height="11" rx="1.5"/><path d="M2 19h20l-2-4H4z"/></svg>`,
    desc: 'Écran du PC, capot ouvert : tes réglages rapides (ombres basses), plus de fps.',
  },
  desktop: {
    name: 'Bureau',
    icon: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="3" width="20" height="13" rx="1.5"/><path d="M8 21h8M12 16v5"/></svg>`,
    desc: 'Écrans externes : ombres et éclairage sur Auto, budget plus bas. Stable.',
  },
}
const modeFile = (m: Mode): string => join(boot.base, 'modes', `${m}.ini`)
const modeBudget = (m: Mode): string => (m === 'laptop' ? config.budgetLaptop : config.budgetDesktop) || 'default'

async function switchMode(next: Mode): Promise<void> {
  if (next === config.mode) return
  if (status.running || foreign) return setNotice('Ferme le jeu avant de changer de mode.', true)
  const now = await call<string | null>('read_text', { path: settingsPath() })
  if (now) await call('write_text', { path: modeFile(config.mode), text: now, backup: 'modes' })
  const target = await call<string | null>('read_text', { path: modeFile(next) })
  if (target) await call('write_text', { path: settingsPath(), text: target, backup: 'settings' })
  else if (now) await call('write_text', { path: modeFile(next), text: now, backup: 'modes' })
  const budget = modeBudget(next)
  const opt = setOption(optionsText || '; options.ini\n', 'stream_budget', budget)
  await call('write_text', { path: optionsPath(), text: opt, backup: 'options' })
  optionsText = opt
  config.mode = next
  await saveConfig()
  settingsText = (await call<string | null>('read_text', { path: settingsPath() })) ?? settingsText
  options = settingsText ? parseSettings(settingsText) : []
  setNotice(`Mode ${MODES[next].name} : réglages et budget ${budget === 'default' ? 'du jeu' : budget + ' Mo'} appliqués`)
  updateStatusBar()
}

function renderModes(): string {
  return `<section class="zh-modes">${(Object.keys(MODES) as Mode[])
    .map(m => {
      const on = config.mode === m
      const b = modeBudget(m)
      return `<button type="button" class="zh-mode${on ? ' is-on' : ''}" data-mode="${m}" aria-pressed="${on}">
        <span class="zh-mode-icon">${MODES[m].icon}</span>
        <span class="zh-mode-text"><span class="zh-mode-name">${MODES[m].name}${on ? ' <span class="zh-badge accent">actif</span>' : ''}</span>
        <span class="zh-mode-desc">${MODES[m].desc}</span>
        <span class="zh-mode-meta">Budget de streaming ${b === 'default' ? 'du jeu' : b + ' Mo'}</span></span>
      </button>`
    })
    .join('')}</section>`
}

// ---------------------------------------------------------------- game

async function play(): Promise<void> {
  if (status.running) {
    await guard(() => call('stop_game'))
    return
  }
  if (foreign) {
    setNotice(`${config.exe} tourne déjà (lancé par un autre lanceur). Ferme-le d’abord.`, true)
    return
  }
  busy = true
  updateLaunchButtons()
  try {
    if (config.autoBackup) {
      try {
        await call('backup_saves', { titleDir: titleDir(), label: 'avant-lancement', auto: true })
      } catch (e) {
        setNotice(`Sauvegarde automatique impossible : ${e}`, true)
      }
    }
    live = emptyLive()
    logLines = []
    status = await call<GameStatus>('launch', { req: { root: root(), exe: config.exe, console: config.console, intro: config.intro } })
    setNotice('Jeu lancé. Bon jeu !')
    if (config.minimizeOnPlay && inTauri) void getCurrentWindow().minimize()
  } catch (e) {
    setNotice(e, true)
  } finally {
    busy = false
    updateLaunchButtons()
    updateStatusBar()
    if (tab === 'play') renderPane()
  }
}

function onLog(lines: string[]): void {
  for (const l of lines) ingest(live, l)
  logLines.push(...lines)
  if (logLines.length > 6000) logLines.splice(0, logLines.length - 5000)
  if (tab === 'console') appendConsole(lines)
  if (tab === 'play') updateLive()
}

function onStatus(s: GameStatus): void {
  const was = status.running
  status = s
  updateLaunchButtons()
  updateStatusBar()
  if (was && !s.running) {
    const mins = live.minutes
    const med = median(mins)
    setNotice(
      s.exitCode === 0 || s.exitCode === null
        ? `Partie terminée${med ? ` · médiane ${med.toFixed(1)} fps en monde ouvert` : ''}.`
        : `Le jeu s’est arrêté (code ${s.exitCode}). Regarde l’onglet Sessions.`,
      !(s.exitCode === 0 || s.exitCode === null),
    )
    sessions = null
    if (inTauri) void getCurrentWindow().unminimize()
  }
  if (tab === 'play' || tab === 'sessions') renderPane()
}

async function pollForeign(): Promise<void> {
  if (status.running) {
    foreign = false
    return
  }
  const before = foreign
  foreign = await call<boolean>('process_running', { name: config.exe }).catch(() => false)
  if (before !== foreign) {
    updateStatusBar()
    updateLaunchButtons()
    if (tab === 'play') renderPane()
  }
}

// ---------------------------------------------------------------- shell

function mountShell(): void {
  app.innerHTML = `
    <div class="app-frame" id="app-frame">
      <div class="titlebar" data-tauri-drag-region>
        <div class="win-controls" aria-label="Fenêtre">
          <button type="button" class="win-btn" data-action="win-min" title="Réduire">${icons.winMin}</button>
          <button type="button" class="win-btn" data-action="win-max" title="Agrandir">${icons.winMax}</button>
          <button type="button" class="win-btn close" data-action="win-close" title="Fermer">${icons.winClose}</button>
        </div>
      </div>
      <div class="shell">
        <aside class="rail" aria-label="Navigation">
          <div class="wordmark" data-tauri-drag-region>
            <span class="wordmark-name zephyr" data-tauri-drag-region>Koro<em>Zephyr</em></span>
            <span class="wordmark-by" data-tauri-drag-region>GTA VI · perso</span>
          </div>
          <nav class="rail-nav" role="tablist" aria-orientation="vertical">
            ${TABS.map(
              t => `<button type="button" class="nav-item" role="tab" data-tab="${t.id}" aria-selected="${t.id === tab}">
                ${t.icon}<span class="nav-label">${t.label}</span>
                <span class="nav-meta">${t.id === 'console' ? '<span class="dot live" id="nav-dot-console" hidden></span>' : ''}</span>
              </button>`,
            ).join('')}
          </nav>
          <div class="rail-footer">
            <div class="rail-update-btn" style="cursor:default">
              <span class="rail-update-ver">v${esc(boot?.version ?? '1.0.0')}</span>
              <span class="rail-update-label">Build perso</span>
            </div>
          </div>
        </aside>
        <div class="workspace">
          <main class="canvas" id="canvas">
            <div class="canvas-inner">
              <header class="page-head">
                <h1 class="page-title" id="page-title"></h1>
                <p class="page-meta" id="page-meta"></p>
              </header>
              <div class="notice" id="notice" role="status" hidden></div>
              <div id="pane" role="tabpanel"></div>
            </div>
          </main>
        </div>
      </div>
      <footer class="actionbar">
        <button type="button" class="foot-status" data-tab="console" title="Console">
          <span class="dot" id="status-dot"></span>
          <span class="rail-status-text" id="status-text">…</span>
        </button>
        <span class="pad-hints" aria-hidden="true">
          <span><i class="pad-glyph cross">✕</i>Valider</span><span><i class="pad-glyph circle">○</i>Retour</span>
          <span><i class="pad-glyph square">□</i>Auto</span><span><i class="pad-key">L1</i><i class="pad-key">R1</i>Pages</span>
          <span><i class="pad-key">OPTIONS</i>Jouer</span>
        </span>
        <button type="button" class="btn text" data-action="open-root" title="Ouvrir le dossier de larp">${icons.folder}<span>Dossier</span></button>
        <button type="button" class="btn primary btn-launch" id="foot-play" data-action="play">${icons.play}<span>Jouer</span></button>
      </footer>
    </div>`
}

const PAGE_META: Record<Tab, [string, string]> = {
  play: ['Jouer', 'Ta build larp avec l’ordonnanceur VODKA, réglée pour la RX 6700S.'],
  graphics: ['Graphismes', 'settings.ini du jeu : chaque changement garde une copie de l’ancien fichier.'],
  engine: ['Moteur', 'Programme lancé, shaders de remplacement et options de koro.env.'],
  saves: ['Sauvegardes', 'Tes parties : copies de sécurité et restauration.'],
  sessions: ['Sessions', 'Tes dernières parties d’après les journaux de larp.'],
  console: ['Console', 'Le journal du jeu, en direct pendant la partie.'],
  launcher: ['Réglages', 'Dossiers, apparence et comportement du lanceur.'],
}

function updateChrome(): void {
  for (const b of document.querySelectorAll<HTMLButtonElement>('.nav-item[data-tab]')) b.setAttribute('aria-selected', String(b.dataset.tab === tab))
  el('page-title')!.textContent = PAGE_META[tab][0]
  el('page-meta')!.textContent = PAGE_META[tab][1]
}

function updateStatusBar(): void {
  const dot = el('status-dot')
  const txt = el('status-text')
  const nav = el('nav-dot-console')
  if (nav) nav.hidden = !status.running
  if (!dot || !txt) return
  if (status.running) {
    dot.className = 'dot live'
    const sec = Math.max(0, Math.floor(Date.now() / 1000) - status.started)
    txt.textContent = `En jeu · ${clock(sec)} · ${status.exe}`
  } else if (foreign) {
    dot.className = 'dot warn'
    txt.textContent = `${config.exe} tourne, lancé par un autre lanceur`
  } else if (!settingsText && !gameDir) {
    dot.className = 'dot warn'
    txt.textContent = 'Dossier de larp introuvable : va dans Réglages'
  } else {
    dot.className = 'dot ok'
    txt.textContent = `Prêt · mode ${MODES[config.mode]?.name ?? ''} · ${config.console === 'series-s' ? 'Series S' : 'Series X'}`
  }
}

function updateLaunchButtons(): void {
  for (const id of ['foot-play', 'hero-play']) {
    const b = el<HTMLButtonElement>(id)
    if (!b) continue
    b.disabled = busy
    b.classList.toggle('is-stop', status.running)
    const label = busy ? 'Lancement…' : status.running ? 'Arrêter' : 'Jouer'
    b.innerHTML = `${status.running ? icons.stop : icons.play}<span>${label}</span>`
  }
}

function selectTab(next: Tab): void {
  tab = next
  updateChrome()
  renderPane()
  void refreshFor(next)
}

async function refreshFor(t: Tab): Promise<void> {
  try {
    if (t === 'saves') await loadSaves()
    else if (t === 'sessions' || (t === 'play' && sessions === null)) await loadSessions()
    else if (t === 'graphics') {
      await loadFiles()
      await loadProfiles()
    } else if (t === 'engine') await loadFiles()
    else if (t === 'console' && !status.running && logLines.length === 0) {
      const a = (await call<string | null>('read_tail', { path: join(logsDir(), 'play.log'), max: 400_000 })) ?? ''
      const b = (await call<string | null>('read_tail', { path: join(logsDir(), 'play.log.err'), max: 400_000 })) ?? ''
      logLines = (a + '\n' + b).split(/\r?\n/).filter(Boolean)
    }
  } catch (e) {
    setNotice(e, true)
  }
  if (tab === t) renderPane()
}

// ---------------------------------------------------------------- controls

function seg(kind: string, key: string, current: string, values: string[], labels?: (v: string) => string): string {
  return `<div class="segmented" role="radiogroup">${values
    .map(
      v =>
        `<button type="button" class="seg-btn" data-seg-kind="${kind}" data-seg-key="${esc(key)}" data-seg-value="${esc(v)}" aria-pressed="${v === current}">${esc((labels ?? vLabel)(v))}</button>`,
    )
    .join('')}</div>`
}

function select(kind: string, key: string, current: string, values: string[], labels?: (v: string) => string): string {
  const list = values.includes(current) ? values : [current, ...values]
  return `<div class="select-wrap"><select class="select-native" data-sel-kind="${kind}" data-sel-key="${esc(key)}">
    ${list.map(v => `<option value="${esc(v)}"${v === current ? ' selected' : ''}>${esc((labels ?? vLabel)(v))}</option>`).join('')}
  </select><span class="select-chevron">${icons.chevron}</span></div>`
}

function sw(kind: string, key: string, checked: boolean, disabled = false): string {
  return `<label class="switch"><input type="checkbox" data-sw-kind="${kind}" data-sw-key="${esc(key)}"${checked ? ' checked' : ''}${disabled ? ' disabled' : ''}><span class="switch-track"></span></label>`
}

function settingControl(o: IniOption): string {
  if (o.key === 'frame_rate') {
    const cur = parseOptions(optionsText).frame_rate
    return seg('opt', 'frame_rate', cur, ['30', '40', '60'])
  }
  const short = o.values.length <= 5 && o.values.every(v => vLabel(v).length <= 11)
  return short ? seg('ini', o.key, o.current, o.values) : select('ini', o.key, o.current, o.values)
}

function settingRow(o: IniOption): string {
  const fr = FR[o.key]
  const label = fr?.[0] ?? o.label
  const desc = o.key === 'frame_rate' ? fr![1]! : fr?.[1] || o.about
  const modified = o.key === 'frame_rate' ? false : o.current !== 'default'
  const next = /next start/.test(o.when)
  return `
    <div class="setting-row ${modified ? 'is-modified' : ''}" data-row-key="${esc(o.key)}">
      <div class="setting-info">
        <div class="setting-label-row">
          <span class="setting-label">${esc(label)}</span>
          <span class="mod-dot" title="Changé"></span>
          ${next ? '<span class="zh-badge" title="Pris en compte au prochain lancement">au relancement</span>' : ''}
        </div>
        <p class="setting-desc">${esc(desc)}${label !== o.label ? ` <span class="zh-env">· ${esc(o.label)}</span>` : ''}</p>
      </div>
      <div class="setting-control-cell${o.values.length > 5 ? ' wide' : ''}">
        ${o.key !== 'frame_rate' ? `<button type="button" class="btn sm icon-only ghost revert-btn" data-revert="${esc(o.key)}" title="Remettre sur Auto"${modified ? '' : ' disabled'}>${icons.revert}</button>` : ''}
        ${settingControl(o)}
      </div>
    </div>`
}

// ---------------------------------------------------------------- pages

function sparkline(values: number[], goal = 30): string {
  if (values.length < 2) return '<div class="zh-subtle">Pas encore assez de minutes en monde ouvert.</div>'
  const max = Math.max(goal + 4, ...values)
  const min = Math.min(goal - 12, ...values)
  const w = 300
  const h = 54
  const x = (i: number): number => (i / (values.length - 1)) * w
  const y = (v: number): number => h - 3 - ((v - min) / (max - min)) * (h - 6)
  const pts = values.map((v, i) => `${x(i).toFixed(1)},${y(v).toFixed(1)}`).join(' ')
  return `<svg class="zh-spark" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none">
    <polygon class="area" points="0,${h} ${pts} ${w},${h}"/>
    <line class="goal" x1="0" x2="${w}" y1="${y(goal)}" y2="${y(goal)}"/>
    <polyline class="line" points="${pts}"/>
  </svg>`
}

function exeLabel(name: string): string {
  if (name === 'larp.exe') return 'Koro Zephyr'
  if (/offi/i.test(name)) return 'LarpCity officiel'
  return name.replace(/\.exe$/i, '')
}

function renderPlay(): string {
  const last = sessions?.[0]
  const set = (k: string): string => options.find(o => o.key === k)?.current ?? 'default'
  const quick = (key: string): string => {
    const o = options.find(x => x.key === key)
    return o ? settingRow(o) : ''
  }
  const exeOptions = exes.length ? exes.map(e => e.name) : [config.exe]
  const liveHtml = status.running
    ? `<section class="live-panel zh-live" id="live-panel">
        ${[
          ['Vraies fps', 'live-fps'],
          ['Affichées', 'live-shown'],
          ['ms / image', 'live-ms'],
          ['Carte', 'live-busy'],
          ['VRAM (Go)', 'live-vram'],
          ['Durée', 'live-time'],
        ]
          .map(([l, id]) => `<div class="live-stat"><span class="live-stat-label">${l}</span><span class="live-stat-val" id="${id}">—</span></div>`)
          .join('')}
      </section>`
    : ''
  return `
    <div class="zh-stack">
      ${foreign ? `<div class="zh-warnbar">${icons.warning}<span>${esc(config.exe)} tourne déjà, lancé par un autre lanceur. Ferme-le avant de lancer depuis Koro Zephyr.</span></div>` : ''}
      ${renderModes()}
      <section class="zh-hero">
        <div>
          <div class="zh-hero-kicker">${status.running ? esc(live.phase) : 'Prêt à jouer'}</div>
          <h2 class="zh-hero-title">Koro <span>Zephyr</span></h2>
          <p class="zh-hero-sub">Build perso de larp avec la répartition du rendu de VODKA 0.7.5. Aucune mise à jour automatique : rien ne remplace ta build sans toi.</p>
          <div class="zh-chips">
            <span class="zh-chip">Programme <b>${esc(config.exe)}</b></span>
            ${last?.commit ? `<span class="zh-chip">Commit <b>${esc(last.commit.slice(0, 7))}</b></span>` : ''}
            <span class="zh-chip">Console <b>${config.console === 'series-s' ? 'Series S' : 'Series X'}</b></span>
            ${last?.gpu ? `<span class="zh-chip">${esc(last.gpu.replace('AMD Radeon ', ''))}</span>` : ''}
          </div>
        </div>
        <div class="zh-hero-actions">
          <button type="button" class="btn primary zh-play" id="hero-play" data-action="play">${icons.play}<span>Jouer</span></button>
          <button type="button" class="btn btn-hero-secondary" data-action="open-game">${icons.folder}<span>Dossier du jeu</span></button>
        </div>
      </section>
      ${liveHtml}
      <section class="quick-card">
        <div class="section-head">
          <h2 class="section-title">Lancement</h2>
        </div>
        <div class="quick-grid">
          <div class="quick-item"><div class="quick-copy"><span class="quick-label">Console</span><small class="quick-hint">Series S demande moins à la carte graphique.</small></div>
            <div class="quick-pair">${seg('cfg', 'console', config.console, ['series-s', 'series-x'], v => (v === 'series-s' ? 'Series S' : 'Series X'))}</div></div>
          <div class="quick-item"><div class="quick-copy"><span class="quick-label">Vidéo d’intro</span><small class="quick-hint">Non = va directement au menu.</small></div>
            <div class="quick-pair">${seg('cfg', 'intro', config.intro ? 'on' : 'off', ['off', 'on'])}</div></div>
          <div class="quick-item"><div class="quick-copy"><span class="quick-label">Build</span><small class="quick-hint">Le programme de bin\\ que Jouer lance.</small></div>
            <div class="quick-pair">${select('cfg', 'exe', config.exe, exeOptions, exeLabel)}</div></div>
        </div>
      </section>
      <section class="quick-card">
        <div class="section-head">
          <h2 class="section-title">Réglages rapides</h2>
          <button type="button" class="link-btn" data-tab="graphics"><span>Tous les graphismes</span>${icons.arrowRight}</button>
        </div>
        <div class="flat-rows">
          ${options.length ? ['frame_rate', 'upscaler_mode', 'frame_generation', 'frame_generator', 'texture_detail'].map(quick).join('') : '<div class="empty-state">settings.ini introuvable : lance le jeu une fois, ou vérifie le dossier dans Réglages.</div>'}
        </div>
      </section>
      <section class="zh-card">
        <div class="zh-card-head">
          <h3 class="zh-card-title">Dernière partie</h3>
          <button type="button" class="link-btn" data-tab="sessions"><span>Toutes les sessions</span>${icons.arrowRight}</button>
        </div>
        ${
          last
            ? `<div class="zh-grid2">
                <div>
                  <div class="zh-big">${fx(last.median)}<small>fps médian</small></div>
                  <dl class="zh-kv">
                    <dt>Quand</dt><dd>${fmtDate(last.start ?? 0)} · ${fmtDur((last.end ?? 0) - (last.start ?? 0))}</dd>
                    <dt>Min / max</dt><dd>${fx(last.worst)} / ${fx(last.best)} fps</dd>
                    <dt>Écran</dt><dd>${esc(last.monitor || '—')}${last.monitor === '2560x1600' ? ' (écran du PC)' : last.monitor ? ' (écran externe)' : ''}</dd>
                    <dt>Fin</dt><dd>${last.crash ? `<span class="zh-badge danger">${esc(last.crash)}</span>` : '<span class="zh-badge ok">normale</span>'}</dd>
                  </dl>
                </div>
                <div>${sparkline(last.minutes)}<div class="zh-subtle" style="margin-top:6px">Images/s par minute en monde ouvert · pointillés = 30</div></div>
              </div>`
            : `<div class="zh-subtle">${sessions === null ? 'Lecture des journaux…' : 'Aucune partie trouvée dans les journaux.'}</div>`
        }
      </section>
      <footer class="facts-bar">
        <span class="fact-item"><span class="dot ${gameDir ? 'ok' : 'warn'}"></span><span>${esc(gameDir ? baseName(gameDir) : 'Dossier du jeu non défini')}</span></span>
        <button type="button" class="fact-item clickable" data-tab="saves">${icons.shieldCheck}<span>${config.autoBackup ? 'Sauvegarde auto avant chaque partie' : 'Sauvegarde auto désactivée'}</span></button>
        <span class="fact-item"><span class="dot ok"></span><span>${esc(exes.find(e => e.name === config.exe) ? `${config.exe} · ${fmtBytes(exes.find(e => e.name === config.exe)!.size)}` : config.exe)}</span></span>
      </footer>
    </div>`
}

function updateLive(): void {
  const set = (id: string, v: string): void => {
    const e = el(id)
    if (e) e.textContent = v
  }
  set('live-fps', fx(live.fps))
  set('live-shown', live.shown ? fx(live.shown, 0) : '—')
  set('live-ms', live.ms ? fx(live.ms) : '—')
  set('live-busy', live.busy !== null ? `${live.busy} %` : '—')
  set('live-vram', live.vram ? `${(live.vram / 1024).toFixed(1)}/${((live.vramBudget ?? 0) / 1024).toFixed(1)}` : '—')
  set('live-time', clock(Math.max(0, Math.floor(Date.now() / 1000) - status.started)))
}

function renderGraphics(): string {
  if (!settingsText) {
    return `<div class="empty-state">Pas de settings.ini dans ${esc(titleDir())}. Lance le jeu une fois : larp le crée.</div>`
  }
  const tabs: [typeof gTab, string][] = [
    ['essentials', 'Essentiel'],
    ['quality', 'Qualité'],
    ['distance', 'Distances & textures'],
    ['advanced', 'Avancé'],
    ['profiles', 'Profils & historique'],
  ]
  let body = ''
  if (gTab === 'profiles') body = renderProfiles()
  else {
    const q = gSearch.trim().toLowerCase()
    let list = options.filter(o => (q ? true : groupOf(o) === gTab))
    if (q) list = list.filter(o => `${o.key} ${o.label} ${FR[o.key]?.[0] ?? ''} ${o.about}`.toLowerCase().includes(q))
    if (gTab === 'essentials' && !q) list.sort((a, b) => ESSENTIAL_KEYS.indexOf(a.key) - ESSENTIAL_KEYS.indexOf(b.key))
    const changed = list.filter(o => o.current !== 'default').length
    body = `
      <div class="adv-search-row">
        <div class="search-wrap">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="g-search" value="${esc(gSearch)}" placeholder="Chercher un réglage (ombres, eau, textures…)" autocomplete="off" spellcheck="false">
        </div>
        <span class="zh-subtle">${list.length} réglages · ${changed} changés</span>
        <button type="button" class="btn sm ghost" data-action="reload-settings">${icons.refresh}<span>Relire</span></button>
      </div>
      ${gTab === 'quality' && !q ? '<p class="zh-subtle" style="margin:0 0 8px">Ces réglages viennent du jeu console ; leur effet exact sur PC n’a pas tous été vérifiés par larp.</p>' : ''}
      <div class="flat-rows">${list.map(settingRow).join('') || '<div class="empty-state">Aucun réglage ne correspond.</div>'}</div>`
  }
  return `
    <div class="settings-shell">
      <div class="tabs-row">
        <div class="underline-tabs" role="tablist">
          ${tabs.map(([id, l]) => `<button type="button" class="underline-tab" data-gtab="${id}" aria-selected="${gTab === id}">${l}</button>`).join('')}
        </div>
        <div class="settings-header-right">
          <span class="sync-pill"><span class="dot ok"></span><span>Copie gardée à chaque changement</span></span>
        </div>
      </div>
      <div class="settings-content">${body}</div>
    </div>`
}

function renderProfiles(): string {
  const prof = profiles.length
    ? profiles
        .map(
          p => `<div class="zh-item">
            <div class="zh-item-main"><div class="zh-item-title">${esc(p.name.replace(/\.ini$/, ''))}</div>
            <div class="zh-item-sub">Enregistré ${fmtDate(p.mtimeMs)}</div></div>
            <div class="actions"><button type="button" class="btn sm primary" data-action="profile-apply" data-path="${esc(p.path)}">Appliquer</button></div>
          </div>`,
        )
        .join('')
    : '<div class="zh-item"><div class="zh-subtle">Aucun profil. Enregistre tes réglages actuels pour pouvoir y revenir en un clic.</div></div>'
  const hist = settingsHistory.slice(0, 25)
  return `
    <div class="zh-stack">
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">Profils</h3></div>
        <div class="zh-row-inline" style="margin-bottom:10px">
          <input class="zh-input grow" id="profile-name" placeholder="Nom du profil (ex. : 30 fps stable, Beau pour les photos)" maxlength="40">
          <button type="button" class="btn sm primary" data-action="profile-save">${icons.plus}<span>Enregistrer les réglages actuels</span></button>
        </div>
        <div class="zh-list">${prof}</div>
      </section>
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">Historique de settings.ini</h3><span class="zh-subtle">Une copie avant chaque changement fait ici</span></div>
        <div class="zh-list">${
          hist.length
            ? hist
                .map(
                  h => `<div class="zh-item"><div class="zh-item-main"><div class="zh-item-title">Avant le ${fmtDate(h.mtimeMs)}</div>
                  <div class="zh-item-sub">${esc(h.name)}</div></div>
                  <div class="actions"><button type="button" class="btn sm" data-action="history-restore" data-path="${esc(h.path)}">${icons.revert}<span>Revenir à cette version</span></button></div></div>`,
                )
                .join('')
            : '<div class="zh-item"><div class="zh-subtle">Rien pour l’instant.</div></div>'
        }</div>
      </section>
    </div>`
}

interface Switch {
  name: string
  label: string
  desc: string
  on: string // value that turns the feature on (null = line commented)
  inverse?: boolean // feature on when the line is commented; off = name=0
}
const SWITCHES: Switch[] = [
  { name: 'LARP_SUBRENDER_LPT', label: 'Ordonnanceur VODKA', desc: 'Répartit la préparation des images sur les 8 threads (dynamic LPT). La raison principale du gain de fps.', on: '', inverse: true },
  { name: 'LARP_LIGHTING_SPLIT', label: 'Découpe de l’éclairage', desc: 'Coupe la phase d’éclairage en 3 ou 4 morceaux préparés en parallèle.', on: '', inverse: true },
  { name: 'LARP_P11_SPLIT', label: 'Découpe de la phase 11', desc: 'Même chose pour la phase 11 du rendu.', on: '', inverse: true },
  { name: 'LARP_LIGHTING_BOOST', label: 'Priorité de l’éclairage', desc: 'L’éclairage passe en premier quand il est sur le chemin critique.', on: '', inverse: true },
  { name: 'LARP_RT_PHASE_BOOST', label: 'Priorité du ray tracing', desc: 'Même chose pour les phases de ray tracing.', on: '', inverse: true },
  { name: 'LARP_OPT_RECORD_PRIORITY', label: 'Priorité haute du rendu', desc: 'Les threads qui préparent les images passent en priorité haute (≈ +1 fps mesuré).', on: '1' },
  { name: 'LARP_SAFE_MODE', label: 'Pas de mode sans échec automatique', desc: 'Après un plantage, larp ne recompile pas tout en mode sans échec.', on: '0' },
  { name: 'LARP_D3D12_DRED', label: 'Enregistreur de plantage GPU', desc: 'Note la commande exacte au prochain « device removed ». Coûte un peu de processeur.', on: '1' },
  { name: 'LARP_CARD_TIMES', label: 'Mesure par étape', desc: 'Temps GPU et processeur de chaque étape. Coûte ≈ 10 % du processeur : pour les tests seulement.', on: '1' },
]

function switchState(s: Switch, env: ReturnType<typeof parseEnv>): boolean {
  const line = env.get(s.name)
  if (s.inverse) return !(line?.active && line.value === '0')
  return !!line?.active && line.value === s.on
}

function renderEngine(): string {
  const env = parseEnv(envText)
  const opts = parseOptions(optionsText)
  const shaderNow = env.get('LARP_SHADER_REPLACE')
  const shaderName = shaderNow?.active ? baseName(shaderNow.value) : ''
  const budget = opts.stream_budget
  const budgets = ['default', '2000', '2500', '3000', '3500', '4000']
  return `
    <div class="zh-stack">
      <section class="zh-card" style="padding:0">
        <div class="zh-card-head" style="padding:14px 16px 0"><h3 class="zh-card-title">Programme lancé</h3>
          <span class="zh-subtle">Les anciennes versions restent dans bin\\ : tu peux revenir en arrière à tout moment.</span></div>
        <div class="zh-list" style="margin-top:8px">${
          exes
            .map(
              e => `<div class="zh-item ${e.name === config.exe ? 'is-current' : ''}">
              <div class="zh-item-main"><div class="zh-item-title">${esc(exeLabel(e.name))} ${e.name === config.exe ? '<span class="zh-badge accent">utilisé</span>' : ''}</div>
              <div class="zh-item-sub">${esc(e.name)} · ${fmtBytes(e.size)} · ${fmtDate(e.mtimeMs)}</div></div>
              <div class="actions">${e.name === config.exe ? '' : `<button type="button" class="btn sm" data-action="use-exe" data-name="${esc(e.name)}">Utiliser</button>`}</div>
            </div>`,
            )
            .join('') || '<div class="zh-item"><div class="zh-subtle">Aucun larp*.exe dans bin\\.</div></div>'
        }</div>
      </section>
      <div class="zh-grid2">
        <section class="zh-card" style="padding:0">
          <div class="zh-card-head" style="padding:14px 16px 0"><h3 class="zh-card-title">Shaders de remplacement</h3></div>
          <div class="zh-list" style="margin-top:8px">${shaderSets
            .map(
              s => `<div class="zh-item ${s.name === shaderName ? 'is-current' : ''}">
              <div class="zh-item-main"><div class="zh-item-title">${esc(s.name)} ${s.name === shaderName ? '<span class="zh-badge accent">utilisé</span>' : ''}</div>
              <div class="zh-item-sub">${fmtDate(s.mtimeMs)}</div></div>
              <div class="actions">${s.name === shaderName ? '' : `<button type="button" class="btn sm" data-action="use-shaders" data-path="${esc(s.path)}">Utiliser</button>`}</div></div>`,
            )
            .join('')}</div>
        </section>
        <section class="zh-card">
          <div class="zh-card-head"><h3 class="zh-card-title">options.ini</h3></div>
          <div class="flat-rows">
            <div class="setting-row"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">Budget de streaming</span></div>
              <p class="setting-desc">Mémoire (Mo) pour les textures et la géométrie streamées. Plus bas = moins de mémoire vidéo, textures plus floues.</p></div>
              <div class="setting-control-cell">${select('opt', 'stream_budget', budget, budgets, v => (v === 'default' ? 'Celui du jeu' : `${v} Mo`))}</div></div>
            <div class="setting-row"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">Version de FSR Frame Gen</span></div>
              <p class="setting-desc">Seulement si tu utilises le générateur FSR.</p></div>
              <div class="setting-control-cell">${select('opt', 'fsr_fg_version', opts.fsr_fg_version, ['default', '3.1'], v => (v === 'default' ? 'La plus récente' : v))}</div></div>
          </div>
        </section>
      </div>
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">Options de koro.env</h3><span class="zh-subtle">Prises en compte au prochain lancement</span></div>
        <div class="flat-rows">${SWITCHES.map(
          s => `<div class="setting-row"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">${esc(s.label)}</span></div>
            <p class="setting-desc">${esc(s.desc)} <span class="zh-env">· ${s.name}</span></p></div>
            <div class="setting-control-cell">${sw('env', s.name, switchState(s, env))}</div></div>`,
        ).join('')}</div>
      </section>
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">koro.env (texte)</h3>
          <div class="zh-row-inline"><button type="button" class="btn sm ghost" data-action="env-reload">${icons.refresh}<span>Relire</span></button>
          <button type="button" class="btn sm primary" data-action="env-save">Enregistrer</button></div></div>
        <textarea class="zh-textarea" id="env-text" spellcheck="false">${esc(envText)}</textarea>
      </section>
    </div>`
}

function renderSaves(): string {
  const row = (b: Entry, auto: boolean): string => `<div class="zh-item">
      <div class="zh-item-main"><div class="zh-item-title">${fmtDate(b.mtimeMs)} ${auto ? '<span class="zh-badge">auto</span>' : ''}</div>
      <div class="zh-item-sub">${esc(b.name)} · ${fmtBytes(b.size)}</div></div>
      <div class="actions">
        <button type="button" class="btn sm ghost" data-action="reveal" data-path="${esc(b.path)}">${icons.folder}</button>
        <button type="button" class="btn sm" data-action="restore" data-path="${esc(b.path)}">${icons.revert}<span>Restaurer</span></button>
      </div></div>`
  return `
    <div class="zh-stack">
      <section class="zh-hero" style="min-height:0;align-items:center">
        <div>
          <div class="zh-hero-kicker">Tes parties</div>
          <div class="zh-big">${savesInfo ? savesInfo.slots : '…'}<small>emplacements · ${savesInfo ? fmtBytes(savesInfo.size) : ''}</small></div>
          <p class="zh-hero-sub">Dernière sauvegarde du jeu : ${savesInfo ? fmtDate(savesInfo.newest) : '…'}<br>${esc(join(titleDir(), 'saves'))}</p>
        </div>
        <div class="zh-hero-actions">
          <input class="zh-input" id="backup-label" placeholder="Nom (facultatif)" maxlength="40">
          <button type="button" class="btn primary" data-action="backup-now"${status.running ? ' title="Le jeu tourne : la copie peut rater une sauvegarde en cours"' : ''}>${icons.download}<span>Copier mes parties</span></button>
          <button type="button" class="btn" data-action="open-saves">${icons.folder}<span>Ouvrir le dossier</span></button>
        </div>
      </section>
      <section class="zh-card">
        <div class="flat-rows">
          <div class="setting-row"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">Copie automatique avant chaque partie</span></div>
            <p class="setting-desc">Koro Zephyr garde les ${config.keepAutoBackups} dernières copies automatiques. Tes copies manuelles ne sont jamais effacées.</p></div>
            <div class="setting-control-cell">${sw('cfg', 'autoBackup', config.autoBackup)}</div></div>
        </div>
      </section>
      <div class="zh-grid2">
        <section class="zh-card" style="padding:0"><div class="zh-card-head" style="padding:14px 16px 0"><h3 class="zh-card-title">Copies manuelles</h3></div>
          <div class="zh-list" style="margin-top:6px">${saveBackups.map(b => row(b, false)).join('') || '<div class="zh-item"><div class="zh-subtle">Aucune pour l’instant.</div></div>'}</div></section>
        <section class="zh-card" style="padding:0"><div class="zh-card-head" style="padding:14px 16px 0"><h3 class="zh-card-title">Copies automatiques</h3></div>
          <div class="zh-list" style="margin-top:6px">${autoBackups.map(b => row(b, true)).join('') || '<div class="zh-item"><div class="zh-subtle">La première sera faite au prochain lancement.</div></div>'}</div></section>
      </div>
      <p class="zh-subtle">Restaurer ne supprime rien : le dossier saves actuel est renommé « saves.before-restore-… » à côté.</p>
    </div>`
}

function renderSessions(): string {
  if (sessions === null) return '<div class="empty-state">Lecture des journaux…</div>'
  const all = sessions.flatMap(s => s.minutes)
  const cards = sessions
    .map(
      s => `<div class="zh-session">
        <div>
          <div class="zh-session-when">${fmtDate(s.start ?? 0)}</div>
          <div class="zh-session-meta">${fmtDur((s.end ?? 0) - (s.start ?? 0))} · ${esc(s.console.replace('Xbox ', '') || '—')}<br>
          ${esc(s.monitor ? (s.monitor === '2560x1600' ? 'Écran du PC' : `Écran externe ${s.monitor}`) : '—')}<br>
          ${s.exe ? esc(s.exe) : ''}${s.commit ? ` · ${esc(s.commit.slice(0, 7))}` : ''}</div>
          <div style="margin-top:8px">${s.crash ? `<span class="zh-badge danger">${esc(s.crash)}</span>` : '<span class="zh-badge ok">Fin normale</span>'}</div>
        </div>
        <div>${sparkline(s.minutes)}
          <div class="zh-session-meta">${s.minutes.length} min en monde ouvert · carte occupée ${s.busyMedian !== null ? s.busyMedian + ' %' : '—'} · mémoire vidéo max ${s.vramPeak ? (s.vramPeak / 1024).toFixed(1) + ' Go' : '—'}</div></div>
        <div class="zh-session-fps"><div class="zh-big">${fx(s.median)}</div><div class="zh-subtle">fps médian</div>
          <div class="zh-subtle" style="margin-top:4px">${fx(s.worst)} – ${fx(s.best)}</div></div>
      </div>`,
    )
    .join('')
  return `
    <div class="zh-stack">
      <div class="zh-row-inline">
        <span class="zh-badge accent">${sessions.length} parties dans les journaux</span>
        ${all.length ? `<span class="zh-badge">médiane globale ${fx(median(all))} fps</span>` : ''}
        <span class="zh-spacer"></span>
        <button type="button" class="btn sm ghost" data-action="sessions-reload">${icons.refresh}<span>Relire</span></button>
        <button type="button" class="btn sm" data-action="open-logs">${icons.folder}<span>Dossier des journaux</span></button>
      </div>
      <section class="zh-card" style="padding:0">${cards || '<div class="empty-state">Aucune partie dans les journaux.</div>'}</section>
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">Plantages enregistrés (crashes.log)</h3></div>
        ${
          crashes.length
            ? crashes
                .slice(0, 8)
                .map(c => `<div style="padding:8px 0;border-top:1px solid var(--line)"><div class="zh-row-inline"><b>${fmtDate(c.when)}</b></div><div class="zh-crash-line">${esc(c.text.slice(0, 260))}</div></div>`)
                .join('')
            : '<div class="zh-subtle">Aucun.</div>'
        }
      </section>
    </div>`
}

function renderConsole(): string {
  return `
    <div class="console-shell">
      <div class="console-toolbar">
        <div class="search-wrap" style="max-width:340px">
          <span class="search-icon">${icons.search}</span>
          <input type="text" class="input" id="log-filter" value="${esc(logFilter)}" placeholder="Filtrer (fps, ERROR, device…)" spellcheck="false">
        </div>
        <div class="console-actions">
          <button type="button" class="filter-pill" data-action="toggle-autoscroll" aria-pressed="${autoScroll}"><span>Défilement auto</span></button>
          <button type="button" class="btn sm" data-action="copy-logs">${icons.copy}<span>Copier</span></button>
          <button type="button" class="btn sm" data-action="open-logs">${icons.folder}<span>Dossier des journaux</span></button>
        </div>
      </div>
      <div class="console-surface">
        <div class="console-output" id="log-console" role="log" tabindex="0"></div>
      </div>
    </div>`
}

function logRow(line: string): HTMLDivElement {
  line = line.replace(/\x1b\[[0-9;]*m/g, '')
  const row = document.createElement('div')
  row.className = 'log-row' + (/\bERROR\b/.test(line) ? ' err' : /\bWARN\b/.test(line) ? ' warn' : '')
  const m = /^\d{4}-\d\d-\d\dT(\d\d:\d\d:\d\d)\.\d+Z\s+(\w+)\s+(.*)$/.exec(line)
  const time = document.createElement('span')
  time.className = 'log-time'
  time.textContent = m ? m[1] : ''
  const src = document.createElement('span')
  src.className = 'log-src'
  src.textContent = m ? m[2].slice(0, 4) : '·'
  const msg = document.createElement('span')
  msg.className = 'log-msg'
  msg.textContent = m ? m[3] : line
  row.append(time, src, msg)
  return row
}

function fillConsole(): void {
  const out = el('log-console')
  if (!out) return
  out.textContent = ''
  const f = logFilter.toLowerCase()
  const list = (f ? logLines.filter(l => l.toLowerCase().includes(f)) : logLines).slice(-2500)
  if (!list.length) {
    out.innerHTML = `<div class="console-empty">${logLines.length ? 'Rien ne correspond au filtre.' : 'Aucun journal pour l’instant. Lance une partie.'}</div>`
    return
  }
  const frag = document.createDocumentFragment()
  for (const l of list) frag.append(logRow(l))
  out.append(frag)
  if (autoScroll) out.scrollTop = out.scrollHeight
}

function appendConsole(lines: string[]): void {
  const out = el('log-console')
  if (!out) return
  out.querySelector('.console-empty')?.remove()
  const f = logFilter.toLowerCase()
  const frag = document.createDocumentFragment()
  for (const l of lines) if (!f || l.toLowerCase().includes(f)) frag.append(logRow(l))
  out.append(frag)
  while (out.childElementCount > 3000) out.firstElementChild?.remove()
  if (autoScroll) out.scrollTop = out.scrollHeight
}

const THEMES: [string, string, string][] = [
  ['zephyr', 'Zephyr', '#2de0c0'],
  ['ember', 'VODKA (orange)', '#f97316'],
  ['sunset', 'Vice City', '#ff5fa2'],
  ['obsidian', 'Obsidienne', '#f5f5f5'],
  ['zinc', 'Zinc', '#a1a1aa'],
]

function renderLauncher(): string {
  return `
    <div class="zh-stack">
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">Dossiers</h3></div>
        <div class="flat-rows">
          <div class="zh-path">
            <div class="setting-label">Dossier de larp</div>
            <p class="setting-desc">Celui qui contient bin\\larp.exe, data\\ et logs\\.</p>
            <div class="zh-row-inline"><input class="zh-input grow" id="root-input" value="${esc(config.larpRoot)}" spellcheck="false">
            <button type="button" class="btn sm" data-action="pick-root">${icons.folder}<span>Parcourir</span></button></div>
          </div>
          <div class="zh-path">
            <div class="setting-label">Dossier du jeu</div>
            <p class="setting-desc">Celui de game_scarlett_master.exe (écrit dans game-dir.txt ; l’ancien est gardé).</p>
            <div class="zh-row-inline"><input class="zh-input grow" id="game-input" value="${esc(gameDir)}" readonly>
            <button type="button" class="btn sm" data-action="pick-game">${icons.folder}<span>Parcourir</span></button></div>
          </div>
        </div>
      </section>
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">Apparence</h3></div>
        <div class="zh-theme-chips">${THEMES.map(([id, l, c]) => `<button type="button" class="zh-theme" data-theme-pick="${id}" aria-pressed="${config.theme === id}"><i style="background:${c}"></i>${l}</button>`).join('')}</div>
        <div class="flat-rows" style="margin-top:12px">
          <div class="setting-row"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">Taille de l’interface</span></div></div>
            <div class="setting-control-cell">${seg('cfg', 'uiScale', String(config.uiScale), ['0.9', '1', '1.1', '1.25'], v => `${Math.round(+v * 100)} %`)}</div></div>
        </div>
      </section>
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">Comportement</h3></div>
        <div class="flat-rows">
          <div class="setting-row"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">Réduire le lanceur pendant la partie</span></div>
            <p class="setting-desc">Il revient tout seul à la fin de la partie.</p></div>
            <div class="setting-control-cell">${sw('cfg', 'minimizeOnPlay', config.minimizeOnPlay)}</div></div>
          <div class="setting-row"><div class="setting-info"><div class="setting-label-row"><span class="setting-label">Copies automatiques gardées</span></div></div>
            <div class="setting-control-cell">${seg('cfg', 'keepAutoBackups', String(config.keepAutoBackups), ['5', '10', '15', '30'])}</div></div>
        </div>
      </section>
      <section class="zh-card">
        <div class="zh-card-head"><h3 class="zh-card-title">À propos</h3>
          <button type="button" class="btn sm ghost" data-action="open-base">${icons.folder}<span>Données du lanceur</span></button></div>
        <p class="zh-muted" style="margin:0;font-size:13px;line-height:1.6">Koro Zephyr ${esc(boot.version)} · lanceur personnel pour la build larp d’Enzo.<br>
        Basé sur larp (LarpCity) et l’ordonnanceur de VODKA 0.7.5 ; l’apparence reprend le lanceur VODKA (vodka-rdna). Tous sous GPL-3.0.<br>
        Copies de réglages et de parties : ${esc(join(boot.base, 'backups'))}</p>
      </section>
    </div>`
}

function renderPane(): void {
  const pane = el('pane')
  if (!pane) return
  const keepScroll = el('canvas')?.scrollTop ?? 0
  const html =
    tab === 'play'
      ? renderPlay()
      : tab === 'graphics'
        ? renderGraphics()
        : tab === 'engine'
          ? renderEngine()
          : tab === 'saves'
            ? renderSaves()
            : tab === 'sessions'
              ? renderSessions()
              : tab === 'console'
                ? renderConsole()
                : renderLauncher()
  el('canvas')?.classList.toggle('is-console', tab === 'console')
  pane.innerHTML = html
  if (tab === 'console') fillConsole()
  if (tab === 'play') {
    updateLaunchButtons()
    if (status.running) updateLive()
  }
  const canvas = el('canvas')
  if (canvas) canvas.scrollTop = keepScroll
}

// ---------------------------------------------------------------- events

function applyTheme(): void {
  document.documentElement.dataset.theme = config.theme
  document.documentElement.style.zoom = String(config.uiScale)
}

async function setCfg(key: keyof Config, value: string | boolean): Promise<void> {
  const cfg = config as unknown as Record<string, unknown>
  if (key === 'intro') cfg.intro = value === 'on' || value === true
  else if (key === 'uiScale' || key === 'keepAutoBackups') cfg[key] = Number(value)
  else cfg[key] = value
  await saveConfig()
  applyTheme()
  updateStatusBar()
}

async function pickFolder(title: string): Promise<string | null> {
  if (!inTauri) return null
  const r = await open({ directory: true, title })
  return typeof r === 'string' ? r : null
}

async function action(name: string, btn: HTMLElement): Promise<void> {
  const path = btn.dataset.path ?? ''
  switch (name) {
    case 'dismiss-notice':
      notice = null
      renderNotice()
      return
    case 'win-min':
      if (inTauri) void getCurrentWindow().minimize()
      return
    case 'win-max':
      if (inTauri) void getCurrentWindow().toggleMaximize()
      return
    case 'win-close':
      if (inTauri) void getCurrentWindow().close()
      return
    case 'play':
      return play()
    case 'open-root':
      return void guard(() => call('open_path', { path: root(), select: false }))
    case 'open-game':
      return void guard(() => call('open_path', { path: gameDir || root(), select: false }))
    case 'open-logs':
      return void guard(() => call('open_path', { path: logsDir(), select: false }))
    case 'open-saves':
      return void guard(() => call('open_path', { path: join(titleDir(), 'saves'), select: false }))
    case 'open-base':
      return void guard(() => call('open_path', { path: boot.base, select: false }))
    case 'reveal':
      return void guard(() => call('open_path', { path, select: true }))
    case 'reload-settings':
      await guard(loadFiles)
      setNotice('settings.ini relu')
      return renderPane()
    case 'use-exe':
      await setCfg('exe', btn.dataset.name!)
      setNotice(`Jouer lancera ${btn.dataset.name}`)
      return renderPane()
    case 'use-shaders':
      await guard(() => setEnvValue('LARP_SHADER_REPLACE', path))
      return renderPane()
    case 'env-reload':
      await guard(loadFiles)
      return renderPane()
    case 'env-save': {
      const text = el<HTMLTextAreaElement>('env-text')!.value
      await guard(async () => {
        await call('write_text', { path: envPath(), text, backup: 'env' })
        envText = text
        setNotice('koro.env enregistré (ancienne version gardée)')
      })
      return renderPane()
    }
    case 'backup-now': {
      const label = el<HTMLInputElement>('backup-label')?.value ?? ''
      const out = await guard(() => call<string>('backup_saves', { titleDir: titleDir(), label, auto: false }))
      if (out) setNotice(`Parties copiées : ${baseName(out)}`)
      await guard(loadSaves)
      return renderPane()
    }
    case 'restore': {
      if (status.running || foreign) return setNotice('Ferme le jeu avant de restaurer une sauvegarde.', true)
      if (!confirm(`Restaurer les parties de « ${baseName(path)} » ?\n\nTes parties actuelles ne sont pas supprimées : le dossier est renommé à côté.`)) return
      const old = await guard(() => call<string>('restore_saves', { zipPath: path, titleDir: titleDir() }))
      if (old) setNotice(`Parties restaurées. Les anciennes sont dans ${baseName(old)}.`)
      await guard(loadSaves)
      return renderPane()
    }
    case 'profile-save': {
      const name = (el<HTMLInputElement>('profile-name')?.value ?? '').trim().replace(/[^\p{L}\p{N} _-]/gu, '').slice(0, 40)
      if (!name || !settingsText) return setNotice('Donne un nom au profil.', true)
      await guard(() => call('write_text', { path: join(boot.base, 'profiles', `${name}.ini`), text: settingsText, backup: 'profiles' }))
      await guard(loadProfiles)
      setNotice(`Profil « ${name} » enregistré`)
      return renderPane()
    }
    case 'profile-apply': {
      const p = await call<string | null>('read_text', { path })
      const fresh = await call<string | null>('read_text', { path: settingsPath() })
      if (!p || !fresh) return
      const keys = parseSettings(fresh).map(o => o.key)
      await guard(() => writeSettings(applyProfile(fresh, keyValues(p), keys), `Profil « ${baseName(path).replace(/\.ini$/, '')} » appliqué`))
      await guard(loadProfiles)
      return renderPane()
    }
    case 'history-restore': {
      const p = await call<string | null>('read_text', { path })
      if (!p) return
      await guard(() => writeSettings(p, 'settings.ini remis à cette version (la version actuelle est gardée dans l’historique)'))
      await guard(loadProfiles)
      return renderPane()
    }
    case 'sessions-reload':
      sessions = null
      renderPane()
      await guard(loadSessions)
      return renderPane()
    case 'toggle-autoscroll':
      autoScroll = !autoScroll
      btn.setAttribute('aria-pressed', String(autoScroll))
      return
    case 'copy-logs':
      await navigator.clipboard.writeText(logLines.slice(-2500).join('\n')).catch(() => undefined)
      setNotice('Journal copié')
      return
    case 'pick-root': {
      const dir = await pickFolder('Dossier de larp (CNF-Larp-Community)')
      if (!dir) return
      await setCfg('larpRoot', dir)
      await guard(loadFiles)
      sessions = null
      return renderPane()
    }
    case 'pick-game': {
      const dir = await pickFolder('Dossier du jeu (game_scarlett_master.exe)')
      if (!dir) return
      await guard(() => call('write_text', { path: join(root(), 'game-dir.txt'), text: dir, backup: 'options' }))
      gameDir = dir
      setNotice('Dossier du jeu enregistré')
      return renderPane()
    }
  }
}

function wire(): void {
  document.addEventListener('click', e => {
    const t = e.target as HTMLElement
    const tabBtn = t.closest<HTMLElement>('[data-tab]')
    if (tabBtn) return selectTab(tabBtn.dataset.tab as Tab)
    const gt = t.closest<HTMLElement>('[data-gtab]')
    if (gt) {
      gTab = gt.dataset.gtab as typeof gTab
      gSearch = ''
      return renderPane()
    }
    const md = t.closest<HTMLElement>('[data-mode]')
    if (md) {
      void guard(() => switchMode(md.dataset.mode as Mode)).then(renderPane)
      return
    }
    const th = t.closest<HTMLElement>('[data-theme-pick]')
    if (th) {
      void setCfg('theme', th.dataset.themePick!).then(renderPane)
      return
    }
    const segBtn = t.closest<HTMLButtonElement>('.seg-btn')
    if (segBtn && !segBtn.disabled) {
      const { segKind, segKey, segValue } = segBtn.dataset
      for (const s of segBtn.parentElement!.querySelectorAll('.seg-btn')) s.setAttribute('aria-pressed', String(s === segBtn))
      void change(segKind!, segKey!, segValue!)
      return
    }
    const rv = t.closest<HTMLButtonElement>('[data-revert]')
    if (rv) return void change('ini', rv.dataset.revert!, 'default')
    const act = t.closest<HTMLElement>('[data-action]')
    if (act) void action(act.dataset.action!, act)
  })
  document.addEventListener('change', e => {
    const t = e.target as HTMLElement
    if (t instanceof HTMLSelectElement && t.dataset.selKind) void change(t.dataset.selKind, t.dataset.selKey!, t.value)
    if (t instanceof HTMLInputElement && t.dataset.swKind) void change(t.dataset.swKind, t.dataset.swKey!, t.checked)
    if (t instanceof HTMLInputElement && t.id === 'root-input') {
      void setCfg('larpRoot', t.value.trim()).then(() => guard(loadFiles)).then(() => ((sessions = null), renderPane()))
    }
  })
  document.addEventListener('input', e => {
    const t = e.target as HTMLInputElement
    if (t.id === 'g-search') {
      gSearch = t.value
      const pos = t.selectionStart
      renderPane()
      const i = el<HTMLInputElement>('g-search')
      if (i) {
        i.focus()
        i.setSelectionRange(pos, pos)
      }
    }
    if (t.id === 'log-filter') {
      logFilter = t.value
      fillConsole()
    }
  })
  document.addEventListener('dblclick', e => {
    if ((e.target as HTMLElement).closest('.titlebar') && inTauri) void getCurrentWindow().toggleMaximize()
  })
}

async function change(kind: string, key: string, value: string | boolean): Promise<void> {
  await guard(async () => {
    if (kind === 'ini') {
      await setSetting(key, String(value))
      if (tab === 'graphics' || tab === 'play') renderPane()
    } else if (kind === 'opt') {
      await setOpt(key, String(value))
      if (tab === 'engine' || tab === 'play' || tab === 'graphics') renderPane()
    } else if (kind === 'cfg') {
      await setCfg(key as keyof Config, value)
      if (key === 'console' || key === 'exe') setNotice(key === 'exe' ? `Jouer lancera ${value}` : `Console : ${value === 'series-s' ? 'Series S' : 'Series X'}`)
      if (tab === 'play' || tab === 'launcher' || tab === 'saves') renderPane()
    } else if (kind === 'env') {
      const s = SWITCHES.find(x => x.name === key)!
      const enable = value === true
      if (s.inverse) await setEnvValue(key, enable ? null : '0')
      else await setEnvValue(key, enable ? s.on : null)
      if (tab === 'engine') renderPane()
    }
  })
}

// ---------------------------------------------------------------- start

async function main(): Promise<void> {
  await initApi()
  boot = await call<Bootstrap>('bootstrap')
  config = boot.config
  applyTheme()
  mountShell()
  updateChrome()
  wire()
  initGamepad()
  on<string[]>('game-log', onLog)
  on<GameStatus>('game-status', onStatus)
  status = await call<GameStatus>('game_status')
  await guard(loadFiles)
  renderPane()
  updateStatusBar()
  updateLaunchButtons()
  void refreshFor('play')
  void pollForeign()
  window.setInterval(() => void pollForeign(), 5000)
  window.setInterval(() => {
    if (status.running) {
      updateStatusBar()
      if (tab === 'play') updateLive()
    }
  }, 1000)
  if (boot.firstRun && !gameDir) setNotice('Bienvenue ! Vérifie le dossier de larp et du jeu dans Réglages.')
}

void main().catch(e => {
  app.innerHTML = `<pre style="padding:24px;color:#f87171;white-space:pre-wrap">${esc(e)}</pre>`
})
