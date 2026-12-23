import { useCallback, useMemo, useRef, useState, type CSSProperties } from 'react'
import { ErrorBlock, InfiniteScroll, List } from 'antd-mobile'
import { useNavigate } from 'react-router-dom'
import SubPage from '@/components/SubPage'
import { api } from '@/api'
import type { KqRecord } from '@/types'
import './kq-records.css'

const WEEKDAY = ['周日', '周一', '周二', '周三', '周四', '周五', '周六']
// 学校接口支持到 50 条/页（pageSize 会被 pageInfo 原样回显），一个月通常 1-10 页
const PAGE_SIZE = 50

const pad2 = (n: number) => String(n).padStart(2, '0')
const fmtDate = (d: Date) => `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`

/** 接口返回 '2026-12-04 18:18:19' → 拆成日期与时分 */
function splitTime(t: string) {
  const s = t || ''
  return { day: s.slice(0, 10), hhmm: s.slice(11, 16) }
}

function dayLabel(day: string) {
  const d = new Date(`${day}T00:00:00`)
  if (Number.isNaN(d.getTime())) return day
  const now = new Date()
  const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()
  const diff = Math.round((todayStart - d.getTime()) / 86400000)
  const md = `${d.getMonth() + 1}月${d.getDate()}日 ${WEEKDAY[d.getDay()]}`
  if (diff === 0) return `今天 · ${md}`
  if (diff === 1) return `昨天 · ${md}`
  return md
}

function monthStart(d: Date) {
  return new Date(d.getFullYear(), d.getMonth(), 1)
}

/**
 * 完整打卡记录：同一套签到接口（/core/Signin/getFreeSignAjax）按月拉取，
 * 服务端分页 + 无限滚动，全部在 App 内完成，不再跳学校 H5。
 */
export default function KqRecordsPage() {
  const navigate = useNavigate()
  const [month, setMonth] = useState(() => monthStart(new Date()))
  const [reloadToken, setReloadToken] = useState(0)
  const [records, setRecords] = useState<KqRecord[]>([])
  const [total, setTotal] = useState<number | null>(null)
  const [hasMore, setHasMore] = useState(true)
  const [error, setError] = useState('')

  const pageRef = useRef(0)
  // 换月/重试时递增，用来丢弃上一轮请求的迟到响应
  const genRef = useRef(0)

  const { begin, end } = useMemo(() => {
    const y = month.getFullYear()
    const m = month.getMonth()
    return { begin: fmtDate(new Date(y, m, 1)), end: fmtDate(new Date(y, m + 1, 0)) }
  }, [month])

  const currentMonth = monthStart(new Date())
  const isThisMonth = month.getTime() === currentMonth.getTime()

  /** 兜底：直接开学校原生打卡页（本页出问题时用） */
  const openNative = () => navigate('/school?target=kq')

  const reset = useCallback(() => {
    genRef.current += 1
    pageRef.current = 0
    setRecords([])
    setTotal(null)
    setError('')
    setHasMore(true)
    setReloadToken((t) => t + 1)
  }, [])

  /** 切月：重置分页后换月（用函数式更新，连点也不会丢步） */
  const goMonth = (step: number) => {
    genRef.current += 1
    pageRef.current = 0
    setRecords([])
    setTotal(null)
    setError('')
    setHasMore(true)
    setReloadToken((t) => t + 1)
    const ceiling = monthStart(new Date()).getTime()
    setMonth((prev) => {
      const next = new Date(prev.getFullYear(), prev.getMonth() + step, 1)
      return next.getTime() > ceiling ? prev : next
    })
  }

  const loadMore = useCallback(async () => {
    const gen = genRef.current
    const next = pageRef.current + 1
    try {
      const res = await api.kqRecords(begin, end, next, PAGE_SIZE)
      if (gen !== genRef.current) return
      pageRef.current = next
      setTotal(res.total)
      setRecords((prev) => (next === 1 ? res.records : [...prev, ...res.records]))
      const size = res.pageSize || PAGE_SIZE
      const reachedEnd =
        res.totalPages > 0
          ? next >= res.totalPages
          : res.records.length < size
      setHasMore(!reachedEnd && res.records.length > 0)
    } catch (e) {
      if (gen !== genRef.current) return
      setError(String(e))
      setHasMore(false)
    }
  }, [begin, end])

  // 按天分组（接口按时间倒序返回，分组后天然有序）
  const groups = useMemo(() => {
    const map = new Map<string, KqRecord[]>()
    for (const r of records) {
      const { day } = splitTime(r.time)
      const arr = map.get(day)
      if (arr) arr.push(r)
      else map.set(day, [r])
    }
    return [...map.entries()]
  }, [records])

  return (
    <SubPage
      title="打卡记录"
      right={
        <a className="jm-nav-action" onClick={openNative}>
          原生页面
        </a>
      }
    >
      <div className="app-card jm-recl-bar">
        <button
          type="button"
          className="jm-recl-nav"
          aria-label="上个月"
          onClick={() => goMonth(-1)}
        >
          ‹
        </button>
        <div className="jm-recl-month">
          <div className="jm-recl-month-label">
            {month.getFullYear()} 年 {month.getMonth() + 1} 月
          </div>
          <div className="jm-recl-month-sub">
            {error ? '查询失败' : total === null ? '加载中…' : `共 ${total} 次签到`}
          </div>
        </div>
        <button
          type="button"
          className="jm-recl-nav"
          aria-label="下个月"
          disabled={isThisMonth}
          onClick={() => goMonth(1)}
        >
          ›
        </button>
      </div>

      <InfiniteScroll
        key={`${begin}-${reloadToken}`}
        className="jm-recl-scroll"
        loadMore={loadMore}
        hasMore={hasMore}
        threshold={160}
      >
        {() => (
          <>
            {error ? (
              <div className="jm-tip jm-tip--error">
                <div>{error}</div>
                <div className="jm-recl-err-actions">
                  <a className="jm-retry" onClick={() => reset()}>
                    重试
                  </a>
                  <a className="jm-retry" onClick={openNative}>
                    打开原生页面
                  </a>
                </div>
              </div>
            ) : null}

            {!error && !hasMore && records.length === 0 ? (
              <ErrorBlock
                status="empty"
                title="这个月没有打卡记录"
                description="换个月份看看"
                style={{ '--image-height': '56px' } as CSSProperties}
              />
            ) : null}

            {groups.map(([day, items]) => (
              <List
                key={day}
                header={
                  <div className="jm-recl-head">
                    <span>{dayLabel(day)}</span>
                    <span className="jm-recl-count">{items.length} 次</span>
                  </div>
                }
                style={{
                  marginTop: 14,
                  borderRadius: 'var(--jm-radius-card)',
                  overflow: 'hidden',
                  boxShadow: 'var(--jm-shadow-card)'
                }}
              >
                {items.map((r, i) => (
                  <List.Item
                    key={`${day}-${i}`}
                    prefix={
                      <span className="jm-recl-time">{splitTime(r.time).hhmm || '--:--'}</span>
                    }
                    description={[r.typeName, r.position].filter(Boolean).join(' · ') || undefined}
                  >
                    {r.title || '签到'}
                  </List.Item>
                ))}
              </List>
            ))}

            {records.length > 0 ? (
              <div className="jm-recl-foot">{hasMore ? '加载中…' : '— 没有更多了 —'}</div>
            ) : null}
          </>
        )}
      </InfiniteScroll>
    </SubPage>
  )
}