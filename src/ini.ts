// settings.ini as larp writes it: every option is a comment block ("; Label. What it does.",
// "; Values: a, b, c. Takes effect ...") followed, when it is not at default, by a `key = value` line.
// The launcher changes only key lines and keeps every comment, as larp's own F10 menu does.
import catalogJson from './data/catalog.json'

export interface IniOption {
  key: string
  label: string
  about: string
  section: string
  values: string[]
  freeform: boolean
  when: string
  env: string | null
  current: string
}

const catalog: { key: string; label: string }[] = catalogJson
const byLabel = [...catalog].sort((a, b) => b.label.length - a.label.length)

function eolOf(text: string): string {
  return text.includes('\r\n') ? '\r\n' : '\n'
}

function keyLine(line: string): { key: string; value: string } | null {
  const t = line.replace(/[;#].*$/, '').trim()
  const m = /^([A-Za-z0-9_.-]+)\s*=\s*(.*)$/.exec(t)
  return m ? { key: m[1].toLowerCase(), value: m[2].trim() } : null
}

function cleanValue(v: string): string {
  return v.replace(/\s*\(.*?\)\s*/g, ' ').trim()
}

interface Block {
  start: number
  end: number // index of the last comment line
  section: string
  lines: string[]
}

function blocks(lines: string[]): Block[] {
  const out: Block[] = []
  let section = ''
  let i = 0
  while (i < lines.length) {
    const l = lines[i].trim()
    const sec = /^\[([^\]]+)\]$/.exec(l)
    if (sec) {
      section = sec[1].toLowerCase()
      i++
      continue
    }
    if (l.startsWith(';')) {
      const start = i
      const body: string[] = []
      while (i < lines.length && lines[i].trim().startsWith(';')) {
        body.push(lines[i].trim().replace(/^;\s?/, ''))
        i++
      }
      if (body.some(b => b.startsWith('Values:'))) out.push({ start, end: i - 1, section, lines: body })
      continue
    }
    i++
  }
  return out
}

function matchLabel(first: string): { key: string; label: string } | null {
  for (const c of byLabel) {
    if (first.startsWith(c.label + '.') || first === c.label || (first.startsWith(c.label) && /[ ,(]/.test(first.charAt(c.label.length)))) {
      return c
    }
  }
  return null
}

export function parseSettings(text: string): IniOption[] {
  const lines = text.split(/\r?\n/)
  const set = new Map<string, string>()
  for (const l of lines) {
    if (l.trim().startsWith(';') || l.trim().startsWith('[')) continue
    const kv = keyLine(l)
    if (kv) set.set(kv.key, kv.value)
  }
  const out: IniOption[] = []
  const seen = new Set<string>()
  for (const b of blocks(lines)) {
    const vi = b.lines.findIndex(x => x.startsWith('Values:'))
    const head = b.lines.slice(0, vi).join(' ')
    let tail = b.lines.slice(vi).join(' ').replace(/^Values:\s*/, '')
    let key: string | null = null
    let label = ''
    const next = lines[b.end + 1] !== undefined ? keyLine(lines[b.end + 1]) : null
    const known = matchLabel(head)
    if (known) {
      key = known.key
      label = known.label
    } else if (next) {
      key = next.key
      label = head.split('. ')[0].replace(/\.$/, '')
    }
    if (!key || seen.has(key)) continue
    seen.add(key)
    const about = head.startsWith(label) ? head.slice(label.length).replace(/^[.,]\s*/, '') : head
    const envMatch = /(LARP_[A-Z0-9_]+) wins/.exec(tail)
    const whenIdx = tail.search(/\.\s+Takes effect/)
    const when = whenIdx >= 0 ? tail.slice(whenIdx + 1).trim().replace(/\s*LARP_[A-Z0-9_]+ wins.*$/, '') : ''
    if (whenIdx >= 0) tail = tail.slice(0, whenIdx)
    const raw = tail.split(/,\s*/).map(s => s.trim()).filter(Boolean)
    const freeform = raw.some(v => /path|number|\bor\b/.test(v))
    const values = [...new Set(raw.map(v => cleanValue(v.replace(/^or\s+/, ''))).filter(v => v && !/path|number/.test(v)))]
    out.push({
      key,
      label,
      about,
      section: b.section,
      values,
      freeform,
      when,
      env: envMatch ? envMatch[1] : null,
      current: set.get(key) ?? 'default',
    })
  }
  return out
}

/** The file with `key` set to `value`; `default` takes the key line out, as larp's menu does. */
export function setValue(text: string, key: string, value: string): string {
  const eol = eolOf(text)
  const lines = text.split(/\r?\n/)
  const at = lines.findIndex(l => !l.trim().startsWith(';') && keyLine(l)?.key === key)
  const line = `${key} = ${value}`
  if (at >= 0) {
    if (value === 'default') lines.splice(at, 1)
    else lines[at] = line
    return lines.join(eol)
  }
  if (value === 'default') return text
  const entry = catalog.find(c => c.key === key)
  if (entry) {
    const b = blocks(lines).find(x => matchLabel(x.lines.slice(0, x.lines.findIndex(y => y.startsWith('Values:'))).join(' '))?.key === key)
    if (b) {
      lines.splice(b.end + 1, 0, line)
      return lines.join(eol)
    }
  }
  while (lines.length && lines[lines.length - 1] === '') lines.pop()
  lines.push(line, '')
  return lines.join(eol)
}

/** Every key line of a settings file, for profiles. */
export function keyValues(text: string): Map<string, string> {
  const m = new Map<string, string>()
  for (const l of text.split(/\r?\n/)) {
    if (l.trim().startsWith(';') || l.trim().startsWith('[')) continue
    const kv = keyLine(l)
    if (kv) m.set(kv.key, kv.value)
  }
  return m
}

/** `text` with the key lines of `profile` applied: keys the profile lacks go back to default. */
export function applyProfile(text: string, profile: Map<string, string>, keys: string[]): string {
  let out = text
  for (const k of keys) out = setValue(out, k, profile.get(k) ?? 'default')
  for (const [k, v] of profile) if (!keys.includes(k)) out = setValue(out, k, v)
  return out
}

// ---- koro.env (NAME=value lines, # comments) and options.ini ----

export interface EnvLine {
  name: string
  value: string
  active: boolean
}

export function parseEnv(text: string): Map<string, EnvLine> {
  const m = new Map<string, EnvLine>()
  for (const raw of text.split(/\r?\n/)) {
    const l = raw.trim()
    const active = !l.startsWith('#') && !l.startsWith(';')
    const body = l.replace(/^[#;]\s*/, '')
    const kv = /^([A-Z][A-Z0-9_]*)=(.*)$/.exec(body)
    if (!kv) continue
    const prev = m.get(kv[1])
    if (prev?.active && !active) continue
    m.set(kv[1], { name: kv[1], value: kv[2].trim(), active })
  }
  return m
}

/** Sets NAME=value (active) or comments it out (`value` null), keeping the other lines. */
export function setEnv(text: string, name: string, value: string | null): string {
  const eol = eolOf(text)
  const lines = text.split(/\r?\n/)
  const re = new RegExp(`^\\s*([#;]\\s*)?${name}=`)
  const idx = lines.map((l, i) => (re.test(l) ? i : -1)).filter(i => i >= 0)
  if (value === null) {
    for (const i of idx) if (!/^\s*[#;]/.test(lines[i])) lines[i] = `# ${lines[i].trim()}`
    return lines.join(eol)
  }
  const line = `${name}=${value}`
  if (idx.length) {
    const active = idx.find(i => !/^\s*[#;]/.test(lines[i]))
    const first = active ?? idx[idx.length - 1]
    lines[first] = line
    for (const i of idx) if (i !== first && !/^\s*[#;]/.test(lines[i])) lines[i] = `# ${lines[i].trim()}`
    return lines.join(eol)
  }
  while (lines.length && lines[lines.length - 1] === '') lines.pop()
  lines.push('', `# Ajouté par Koro Zephyr`, line, '')
  return lines.join(eol)
}

export function parseOptions(text: string): Record<string, string> {
  const o: Record<string, string> = { frame_rate: '60', stream_budget: 'default', fsr_fg_version: 'default' }
  for (const l of text.split(/\r?\n/)) {
    const kv = keyLine(l)
    if (kv) o[kv.key] = kv.value.toLowerCase()
  }
  return o
}

export function setOption(text: string, key: string, value: string): string {
  const eol = eolOf(text)
  const lines = text.split(/\r?\n/)
  const at = lines.findIndex(l => !l.trim().startsWith(';') && keyLine(l)?.key === key)
  if (at >= 0) lines[at] = `${key} = ${value}`
  else {
    while (lines.length && lines[lines.length - 1] === '') lines.pop()
    lines.push(`${key} = ${value}`, '')
  }
  return lines.join(eol)
}
