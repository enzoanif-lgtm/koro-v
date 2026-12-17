import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

type Mock = {
  call: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>
  on: (event: string, cb: (payload: unknown) => void) => void
}
let mock: Mock | null = null

export async function initApi(): Promise<void> {
  if (!inTauri && import.meta.env.DEV) mock = (await import('./mock')) as Mock
}

export function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (mock) return mock.call(cmd, args) as Promise<T>
  return invoke<T>(cmd, args)
}

export function on<T>(event: string, cb: (payload: T) => void): void {
  if (mock) {
    mock.on(event, cb as (p: unknown) => void)
    return
  }
  void listen<T>(event, e => cb(e.payload))
}
