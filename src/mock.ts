// Browser-only stand-in for the Rust side (vite dev), with Enzo's real files as fixtures.
const raw = import.meta.glob('../fixtures/*', { query: '?raw', import: 'default', eager: true }) as Record<string, string>
const fx = (n: string): string | null => raw[`../fixtures/${n}`] ?? null

const ROOT = 'C:\\Users\\enzoa\\AppData\\Local\\CNF-Larp-Community'
const BASE = 'C:\\Users\\enzoa\\AppData\\Local\\fr.enzo.koro-zephyr'
const files = new Map<string, string>()
const put = (p: string, n: string): void => {
  const v = fx(n)
  if (v !== null) files.set(p, v.replace(/^\uFEFF/, ''))
}
put(`${ROOT}\\data\\7952987A\\settings.ini`, 'settings.ini')
put(`${ROOT}\\options.ini`, 'options.ini')
put(`${ROOT}\\bin\\koro.env`, 'koro.env')
put(`${ROOT}\\data\\7952987A\\crashes.log`, 'crashes.log')
put(`${ROOT}\\logs\\play.log`, 'sessA.log')
put(`${ROOT}\\logs\\play.prev1.log.err`, 'sessB.err')
files.set(`${ROOT}\\logs\\play.prev1.log`, '')
files.set(`${ROOT}\\game-dir.txt`, 'C:\\Users\\enzoa\\Downloads\\gta 6 test\\GTA6.Xbox.v1.0.2.1-CYBERLEEK')

const day = Date.parse('2026-12-16T12:00:00Z')
const ent = (name: string, dir: string, isDir: boolean, size: number, mt: number) => ({ name, path: `${dir}\\${name}`, isDir, size, mtimeMs: mt })
const dirs: Record<string, ReturnType<typeof ent>[]> = {
  [`${ROOT}\\bin`]: [
    ent('larp.exe', `${ROOT}\\bin`, false, 24892416, day + 3600e3 * 5),
    ent('larp_1.4-merge.exe', `${ROOT}\\bin`, false, 24871936, day - 3600e3 * 20),
    ent('larp_1.4-zones.exe', `${ROOT}\\bin`, false, 24801936, day - 3600e3 * 30),
    ent('larp_1.3-koro.exe', `${ROOT}\\bin`, false, 23871936, day - 3600e3 * 60),
    ent('larp_offi.exe', `${ROOT}\\bin`, false, 23071936, day - 3600e3 * 90),
    ent('shader-replace', `${ROOT}\\bin`, true, 0, day - 3600e3 * 90),
    ent('shader-replace-v14', `${ROOT}\\bin`, true, 0, day - 3600e3 * 10),
  ],
  [`${ROOT}\\data\\7952987A\\saves`]: [ent('0009000000000001', `${ROOT}\\data\\7952987A\\saves`, true, 0, day)],
  [`${ROOT}\\data\\7952987A\\saves\\0009000000000001`]: [ent('00000000-0000-0000-0000-00007952987a', `${ROOT}\\data\\7952987A\\saves\\0009000000000001`, true, 0, day)],
  [`${ROOT}\\data\\7952987A\\saves\\0009000000000001\\00000000-0000-0000-0000-00007952987a`]: [
    ent('Player~333dc56ddffd8ea0', `x`, true, 0, day),
    ent('SARC0000~f3a9b4e1a0576c96', `x`, true, 0, day + 3600e3 * 8),
    ent('SARC0001~f3a9b5e1a0576e49', `x`, true, 0, day - 3600e3 * 30),
  ],
  [`${BASE}\\backups\\saves`]: [ent('saves-1797290000000-avant-mission.zip', `${BASE}\\backups\\saves`, false, 812345, day - 3600e3 * 9)],
  [`${BASE}\\backups\\saves-auto`]: [
    ent('saves-1797450000000-avant-lancement.zip', `${BASE}\\backups\\saves-auto`, false, 815345, day + 3600e3 * 10),
    ent('saves-1797440000000-avant-lancement.zip', `${BASE}\\backups\\saves-auto`, false, 814345, day + 3600e3 * 8),
  ],
}

const listeners = new Map<string, ((p: unknown) => void)[]>()
const emit = (e: string, p: unknown): void => listeners.get(e)?.forEach(cb => cb(p))
let cfg = {
  larpRoot: ROOT,
  exe: 'larp.exe',
  console: 'series-s',
  intro: false,
  theme: new URLSearchParams(location.search).get('theme') ?? 'zephyr',
  autoBackup: true,
  keepAutoBackups: 15,
  minimizeOnPlay: true,
  uiScale: 1,
  mode: 'desktop',
  budgetLaptop: '2800',
  budgetDesktop: '2500',
}
let running = false

export function on(event: string, cb: (p: unknown) => void): void {
  listeners.set(event, [...(listeners.get(event) ?? []), cb])
}

export async function call(cmd: string, a: Record<string, any> = {}): Promise<unknown> {
  switch (cmd) {
    case 'bootstrap':
      return { version: '1.0.0', base: BASE, config: cfg, firstRun: false }
    case 'save_config':
      cfg = a.config
      return null
    case 'read_text':
      return files.get(a.path) ?? null
    case 'read_tail':
      return (files.get(a.path) ?? '').slice(-a.max).replace(/\x1b\[[0-9;]*m/g, '')
    case 'write_text':
      files.set(a.path, a.text)
      return null
    case 'list_dir':
      return dirs[a.path] ?? []
    case 'folder_size':
      return 1240000
    case 'game_status':
      return { running, pid: null, started: 0, exe: '', exitCode: null }
    case 'process_running':
      return false
    case 'backup_saves':
      return `${BASE}\\backups\\saves\\saves-x.zip`
    case 'launch': {
      running = true
      const started = Math.floor(Date.now() / 1000) - 754
      const lines = (fx('sessB.err') ?? '').replace(/\x1b\[[0-9;]*m/g, '').split('\n').filter(l => /host: |frame generation shown|card's own in use|minute \d+:/.test(l)).slice(800)
      let i = 0
      window.setInterval(() => emit('game-log', lines.slice(i, (i += 4))), 300)
      return { running: true, pid: 1234, started, exe: cfg.exe, exitCode: null }
    }
    case 'stop_game':
      running = false
      emit('game-status', { running: false, pid: null, started: 0, exe: cfg.exe, exitCode: 0 })
      return null
    default:
      return null
  }
}
