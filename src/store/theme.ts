import { create } from 'zustand'
import { DEFAULT_ACCENT, isAccentId, type AccentId } from '@/theme/accents'

const ACCENT_KEY = 'jm_accent'
const SCHEME_KEY = 'jm_scheme'

/** 明暗设置：跟随系统 / 强制浅色 / 强制深色 */
export type SchemeMode = 'system' | 'light' | 'dark'
/** 实际生效的明暗 */
export type ResolvedScheme = 'light' | 'dark'

export const SCHEME_OPTIONS: { label: string; value: SchemeMode }[] = [
  { label: '跟随系统', value: 'system' },
  { label: '浅色', value: 'light' },
  { label: '深色', value: 'dark' }
]

export const SCHEME_LABEL: Record<SchemeMode, string> = {
  system: '跟随系统',
  light: '浅色',
  dark: '深色'
}

export function isSchemeMode(v: string): v is SchemeMode {
  return v === 'system' || v === 'light' || v === 'dark'
}

function darkQuery(): MediaQueryList | null {
  try {
    return typeof window !== 'undefined' && window.matchMedia
      ? window.matchMedia('(prefers-color-scheme: dark)')
      : null
  } catch {
    return null
  }
}

function loadAccent(): AccentId {
  try {
    const saved = localStorage.getItem(ACCENT_KEY)
    return saved && isAccentId(saved) ? saved : DEFAULT_ACCENT
  } catch {
    return DEFAULT_ACCENT
  }
}

function loadScheme(): SchemeMode {
  try {
    const saved = localStorage.getItem(SCHEME_KEY)
    return saved && isSchemeMode(saved) ? saved : 'system'
  } catch {
    return 'system'
  }
}

/** 把设置解析成实际生效的明暗（跟随系统时读媒体查询） */
export function resolveScheme(mode: SchemeMode): ResolvedScheme {
  if (mode !== 'system') return mode
  return darkQuery()?.matches ? 'dark' : 'light'
}

/** 原生侧桥接（MainActivity 注入的 JMNative）：同步状态栏图标、窗口底色与系统夜间模式 */
interface NativeThemeBridge {
  setTheme?: (scheme: string, mode: string) => void
}

interface ThemeState {
  accent: AccentId
  scheme: SchemeMode
  setAccent: (id: AccentId) => void
  setScheme: (mode: SchemeMode) => void
}

export const useThemeStore = create<ThemeState>((set) => ({
  accent: loadAccent(),
  scheme: loadScheme(),
  setAccent: (id) => {
    try {
      localStorage.setItem(ACCENT_KEY, id)
    } catch {
      /* 忽略 */
    }
    set({ accent: id })
  },
  setScheme: (mode) => {
    try {
      localStorage.setItem(SCHEME_KEY, mode)
    } catch {
      /* 忽略 */
    }
    set({ scheme: mode })
  }
}))

/** 把当前主题写到 <html data-accent>，App 挂载时调用 */
export function applyAccent(id: AccentId) {
  document.documentElement.dataset.accent = id
}

let mediaListening = false

/**
 * 把明暗写到 <html data-scheme>，App 挂载 / 设置变更时调用。
 * 同时同步 antd-mobile 的 data-prefers-color-scheme、浏览器主题色，
 * 以及原生侧（状态栏图标反色、窗口与 WebView 底色）。
 */
export function applyScheme(mode: SchemeMode) {
  const effective = resolveScheme(mode)
  const dark = effective === 'dark'
  const root = document.documentElement

  root.dataset.scheme = effective
  // antd-mobile 自带的深色变量走这个属性
  root.dataset.prefersColorScheme = effective
  root.style.colorScheme = effective

  const meta = document.querySelector('meta[name="theme-color"]')
  if (meta) meta.setAttribute('content', dark ? '#0f1216' : '#f5f6f8')

  try {
    const bridge = (window as unknown as { JMNative?: NativeThemeBridge }).JMNative
    bridge?.setTheme?.(effective, mode)
  } catch {
    /* 浏览器预览没有原生桥 */
  }

  if (!mediaListening) {
    mediaListening = true
    const q = darkQuery()
    // 仅「跟随系统」时需要对系统明暗变化作出反应
    q?.addEventListener('change', () => {
      if (useThemeStore.getState().scheme === 'system') applyScheme('system')
    })
  }
}

