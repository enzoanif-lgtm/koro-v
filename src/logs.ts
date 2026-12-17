// Reads larp's play logs (play.log and play.log.err) into a session summary.

export interface Session {
  file: string
  start: number | null // ms since epoch
  end: number | null
  commit: string
  exe: string
  sha: string
  gpu: string
  monitor: string
  console: string
  minutes: number[]
  median: number | null
  best: number | null
  worst: number | null
  crash: string | null
  vramPeak: number | null
  vramBudget: number | null
  busyMedian: number | null
}

const TS = /^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?Z)/

export function median(values: number[]): number | null {
  if (!values.length) return null
  const s = [...values].sort((a, b) => a - b)
  const m = s.length >> 1
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2
}

export function parseSession(file: string, text: string): Session {
  const s: Session = {
    file,
    start: null,
    end: null,
    commit: '',
    exe: '',
    sha: '',
    gpu: '',
    monitor: '',
    console: '',
    minutes: [],
    median: null,
    best: null,
    worst: null,
    crash: null,
    vramPeak: null,
    vramBudget: null,
    busyMedian: null,
  }
  const busy: number[] = []
  const lines = text.split(/\r?\n/)
  for (const raw of lines) {
    const line = raw.replace(/\x1b\[[0-9;]*m/g, '')
    const ts = TS.exec(line)
    if (ts) {
      const t = Date.parse(ts[1])
      if (!Number.isNaN(t)) {
        if (s.start === null || t < s.start) s.start = t
        if (s.end === null || t > s.end) s.end = t
      }
    }
    if (!s.commit) {
      const m = /^larp\s+build .*commit ([0-9a-f]+)/.exec(line)
      if (m) s.commit = m[1]
    }
    if (!s.exe) {
      const m = /^exe\s+(\S+) \d+ bytes, SHA-256 ([0-9a-f]+)/.exec(line)
      if (m) {
        s.exe = m[1]
        s.sha = m[2]
      }
    }
    if (!s.gpu) {
      const m = /^gpu\s+(.+?) \(vendor/.exec(line)
      if (m) s.gpu = m[1]
    }
    if (!s.console) {
      const m = /^console\s+(Xbox Series [SX])/.exec(line)
      if (m) s.console = m[1]
    }
    if (!s.monitor) {
      const m = /swap chain (\d+x\d+) on a (\d+x\d+) monitor/.exec(line)
      if (m) s.monitor = m[2]
    }
    const minute = /minute \d+: in the world ([\d.]+) fps/.exec(line)
    if (minute) s.minutes.push(parseFloat(minute[1]))
    const vram = /the card's own in use (\d+) MB of a budget of (\d+) MB/.exec(line)
    if (vram) {
      const used = +vram[1]
      if (s.vramPeak === null || used > s.vramPeak) s.vramPeak = used
      s.vramBudget = +vram[2]
    }
    const b = /(\d+) draws\/frame.*?card about (\d+)% busy/.exec(line)
    if (b && +b[1] > 3000) busy.push(+b[2])
    if (!s.crash && /host GPU device removed|device removed:|unhandled exception/.test(line) && /ERROR|larp:/.test(line)) {
      const hung = /0x887A0006/i.test(line) ? 'carte graphique bloquée (0x887A0006)' : /0x887A0005/i.test(line) ? 'carte graphique perdue (0x887A0005)' : /unhandled exception/.test(line) ? 'plantage du programme' : 'carte graphique perdue'
      s.crash = hung
    }
  }
  s.median = median(s.minutes)
  s.best = s.minutes.length ? Math.max(...s.minutes) : null
  s.worst = s.minutes.length ? Math.min(...s.minutes) : null
  s.busyMedian = median(busy)
  return s
}

export interface LiveMetrics {
  fps: number | null
  ms: number | null
  shown: number | null
  busy: number | null
  vram: number | null
  vramBudget: number | null
  minutes: number[]
  draws: number | null
  phase: string
}

export function emptyLive(): LiveMetrics {
  return { fps: null, ms: null, shown: null, busy: null, vram: null, vramBudget: null, minutes: [], draws: null, phase: 'Démarrage…' }
}

/** Updates the live numbers from one new log line. */
export function ingest(m: LiveMetrics, line: string): void {
  let r = /host: ([\d.]+) fps, ([\d.]+) ms\/frame.*?(\d+) draws\/frame(?:.*?card about (\d+)% busy)?/.exec(line)
  if (r) {
    m.fps = +r[1]
    m.ms = +r[2]
    m.draws = +r[3]
    if (r[4]) m.busy = +r[4]
    m.phase = +r[3] > 1500 ? 'En jeu' : 'Menu / chargement'
    return
  }
  r = /frame generation shown: ([\d.]+) pictures\/s/.exec(line)
  if (r) {
    m.shown = +r[1]
    return
  }
  r = /the card's own in use (\d+) MB of a budget of (\d+) MB/.exec(line)
  if (r) {
    m.vram = +r[1]
    m.vramBudget = +r[2]
    return
  }
  r = /minute \d+: in the world ([\d.]+) fps/.exec(line)
  if (r) {
    m.minutes.push(+r[1])
    return
  }
  if (/pipelines?.*(compil|warm|prepar)/i.test(line) && m.fps === null) m.phase = 'Préparation des shaders…'
}
