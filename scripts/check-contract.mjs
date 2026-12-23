#!/usr/bin/env node
/**
 * 契约校验脚本（零依赖，方案 §10.5 / 阶段 3）
 *
 * 1) DTO 契约：解析 Rust 的 #[derive(Serialize)] 结构体与 serde(rename)，
 *    生成 src/types/generated.ts 并与仓库中的文件比对，防止 Rust / TS 两边漂移。
 * 2) 命令契约：解析 lib.rs 的 generate_handler! 注册表，
 *    与 src/api/commands.ts 的 CMD 常量表比对，防止「Rust 改命令名、前端静默失效」。
 *
 * 用法：
 *   node scripts/check-contract.mjs          校验（CI 用；不一致则退出码 1）
 *   node scripts/check-contract.mjs --write  重新生成 src/types/generated.ts
 */

import { readFileSync, writeFileSync, readdirSync, statSync, existsSync, mkdirSync } from 'node:fs'
import { join, dirname, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..')
const RUST_SRC = join(ROOT, 'src-tauri', 'src')
const GENERATED = join(ROOT, 'src', 'types', 'generated.ts')
const COMMANDS_TS = join(ROOT, 'src', 'api', 'commands.ts')
const WRITE = process.argv.includes('--write')
const DQ = String.fromCharCode(34)

function rustFiles(dir) {
  const out = []
  for (const entry of readdirSync(dir).sort()) {
    const full = join(dir, entry)
    if (statSync(full).isDirectory()) out.push(...rustFiles(full))
    else if (entry.endsWith('.rs')) out.push(full)
  }
  return out
}

function matchBrace(src, open) {
  let depth = 0
  for (let i = open; i < src.length; i += 1) {
    if (src[i] === '{') depth += 1
    else if (src[i] === '}') {
      depth -= 1
      if (depth === 0) return i
    }
  }
  return -1
}

const STRUCT_RE = new RegExp(
  '#\\[derive\\(([^)]*)\\)\\]\\s*((?:#\\[[^\\]]*\\]\\s*)*)pub\\s+struct\\s+(\\w+)\\s*\\{',
  'g'
)
const RENAME_RE = new RegExp('rename\\s*=\\s*' + DQ + '([^' + DQ + ']+)' + DQ)
const RENAME_ALL_RE = new RegExp('rename_all\\s*=\\s*' + DQ + '([^' + DQ + ']+)' + DQ)

/** 解析结构体体内的字段（按行扫描，容忍文档注释与多行属性） */
function parseFields(body) {
  const fields = []
  let pending = []
  for (const raw of body.split('\n')) {
    const line = raw.trim()
    if (line.startsWith('#[')) {
      pending.push(line.slice(2, line.lastIndexOf(']')))
      continue
    }
    if (line.startsWith('//')) continue
    if (!line.startsWith('pub ')) continue
    const m = line.match(/^pub\s+(\w+)\s*:\s*(.+?)\s*,?\s*$/)
    if (!m) continue
    const attrs = pending.join(' ')
    pending = []
    if (/\bskip\b/.test(attrs) && !/skip_serializing/.test(attrs)) continue
    const rn = attrs.match(RENAME_RE)
    fields.push({ name: m[1], rename: rn ? rn[1] : null, ty: m[2] })
  }
  return fields
}

function parseStructs(source) {
  const structs = []
  STRUCT_RE.lastIndex = 0
  let m
  while ((m = STRUCT_RE.exec(source)) !== null) {
    if (!/\bSerialize\b/.test(m[1])) continue
    const name = m[3]
    const open = source.indexOf('{', m.index + m[0].length - 1)
    const close = matchBrace(source, open)
    if (close < 0) continue
    const body = source.slice(open + 1, close)
    const structAttrs = m[2] || ''
    const rn = structAttrs.match(RENAME_RE)
    const ra = structAttrs.match(RENAME_ALL_RE)
    structs.push({
      name,
      rename: rn ? rn[1] : null,
      renameAll: ra ? ra[1] : null,
      fields: parseFields(body)
    })
  }
  return structs
}

/** Rust 类型 → TypeScript 类型 */
function tsType(rust, known) {
  const t = rust.trim().replace(/\s+/g, ' ')
  let m
  if ((m = t.match(/^Vec<(.*)>$/))) return tsType(m[1], known) + '[]'
  if ((m = t.match(/^Option<(.*)>$/))) return tsType(m[1], known) + ' | null'
  if ((m = t.match(/^(?:HashMap|BTreeMap)<\s*String\s*,\s*(.*)>$/))) {
    return 'Record<string, ' + tsType(m[1], known) + '>'
  }
  if (t === 'String' || t === 'str' || t === '&str' || t === 'Cow<str>') return 'string'
  if (t === 'bool') return 'boolean'
  if (/^(?:i|u)(?:8|16|32|64|128|size)$/.test(t)) return 'number'
  if (/^f(?:32|64)$/.test(t)) return 'number'
  if (t === 'serde_json::Value' || t === 'Value') return 'unknown'
  if (t === '()') return 'null'
  if (known.has(t)) return t
  return 'unknown'
}

function camel(name) {
  return name.replace(/_([a-z0-9])/g, (_, c) => c.toUpperCase())
}

function render(structs) {
  const known = new Set(structs.map((s) => s.name))
  const lines = [
    '// 本文件由 scripts/check-contract.mjs 自动生成，请勿手工修改。',
    '//',
    '// 契约来源：src-tauri/src 下所有 #[derive(Serialize)] 的 Rust DTO。',
    '// 修改 Rust 字段后请运行：node scripts/check-contract.mjs --write',
    ''
  ]
  for (const s of structs) {
    const tname = s.rename || s.name
    lines.push('/** Rust: ' + s.name + ' */')
    lines.push('export interface ' + tname + ' {')
    for (const f of s.fields) {
      const key = f.rename || (s.renameAll === 'camelCase' ? camel(f.name) : f.name)
      lines.push('  ' + key + ': ' + tsType(f.ty, known))
    }
    lines.push('}')
    lines.push('')
  }
  return lines.join('\n')
}

/** 从 lib.rs 的 generate_handler! 列表取已注册命令名 */
function parseRegisteredCommands(source) {
  const m = source.match(/tauri::generate_handler!\s*\[([\s\S]*?)\]/)
  if (!m) return []
  return m[1]
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
    .map((s) => s.replace(/^[a-z_]+::/, ''))
}

// ---------------------------------------------------------------------------
// 主流程
// ---------------------------------------------------------------------------

const files = rustFiles(RUST_SRC)
const allStructs = []
let registered = []
for (const file of files) {
  const source = readFileSync(file, 'utf8')
  allStructs.push(...parseStructs(source))
  if (file.endsWith('lib.rs')) registered = parseRegisteredCommands(source)
}

const seen = new Set()
const structs = allStructs
  .filter((s) => {
    if (seen.has(s.name)) return false
    seen.add(s.name)
    return true
  })
  .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))

const generated = render(structs)
let failed = false

// --- 1. DTO 契约 ---
if (!existsSync(GENERATED)) {
  if (WRITE) {
    mkdirSync(dirname(GENERATED), { recursive: true })
    writeFileSync(GENERATED, generated, 'utf8')
    console.log('✔ 已生成 ' + relative(ROOT, GENERATED))
  } else {
    console.error('✘ 缺少 ' + relative(ROOT, GENERATED) + '，请运行：node scripts/check-contract.mjs --write')
    failed = true
  }
} else if (readFileSync(GENERATED, 'utf8') !== generated) {
  if (WRITE) {
    writeFileSync(GENERATED, generated, 'utf8')
    console.log('✔ 已更新 ' + relative(ROOT, GENERATED))
  } else {
    console.error('✘ Rust DTO 与 ' + relative(ROOT, GENERATED) + ' 不一致（' + structs.length + ' 个结构体）')
    console.error('  请运行：node scripts/check-contract.mjs --write')
    failed = true
  }
} else {
  console.log('✔ DTO 契约一致（' + structs.length + ' 个结构体）')
}

// --- 2. 命令契约 ---
if (existsSync(COMMANDS_TS)) {
  const ts = readFileSync(COMMANDS_TS, 'utf8')
  const tableMatch = ts.match(/export const CMD = \{([\s\S]*?)\} as const/)
  if (!tableMatch) {
    console.error('✘ ' + relative(ROOT, COMMANDS_TS) + ' 中找不到 CMD 常量表')
    failed = true
  } else {
    const declared = [...tableMatch[1].matchAll(/'([^']+)'/g)].map((m) => m[1])
    const missing = registered.filter((c) => !declared.includes(c))
    const extra = declared.filter((c) => !registered.includes(c))
    if (missing.length || extra.length) {
      console.error('✘ 命令契约不一致')
      if (missing.length) console.error('  Rust 已注册但 CMD 表缺少：' + missing.join(', '))
      if (extra.length) console.error('  CMD 表多余（Rust 未注册）：' + extra.join(', '))
      failed = true
    } else {
      console.log('✔ 命令契约一致（' + declared.length + ' 个命令）')
    }
  }
} else {
  console.log('· 尚未建立 src/api/commands.ts，跳过命令契约校验')
}

process.exit(failed ? 1 : 0)
