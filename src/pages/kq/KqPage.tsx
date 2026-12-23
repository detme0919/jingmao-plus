import { useEffect, useState, type CSSProperties } from 'react'
import { Button, Card, Dialog, ErrorBlock, Input, List, SpinLoading, Switch, Toast } from 'antd-mobile'
import { useNavigate } from 'react-router-dom'
import SubPage from '@/components/SubPage'
import { ClockIcon, IconTile } from '@/components/icons'
import { api } from '@/api'
import type { KqProfile, KqRecord } from '@/types'

/** 打卡考勤：独立账号登录（Rust 直连）、定位打卡、今日记录 */
export default function KqPage() {
  const navigate = useNavigate()
  const [authed, setAuthed] = useState<boolean | null>(null)
  const [profile, setProfile] = useState<KqProfile | null>(null)
  const [records, setRecords] = useState<KqRecord[]>([])
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const [remember, setRemember] = useState(false)
  const [bleState, setBleState] = useState<number>(-1)
  const [logging, setLogging] = useState(false)
  const [punching, setPunching] = useState(false)
  const [loading, setLoading] = useState(false)

  const loadAll = async () => {
    setLoading(true)
    try {
      const p = await api.kqProfile()
      setProfile(p)
      setAuthed(true)
      setRecords(await api.kqToday())
      api.bleStatus().then(setBleState).catch(() => setBleState(-1))
    } catch {
      setAuthed(false)
      setProfile(null)
      try {
        const cred = await api.kqSavedCred()
        if (cred.remember && cred.username) {
          setUsername(cred.username)
          setRemember(true)
        }
      } catch {
        /* 忽略 */
      }
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    loadAll()
  }, [])

  const login = async () => {
    if (logging) return
    setLogging(true)
    try {
      const info = await api.kqLogin(username.trim(), password, remember)
      Toast.show({ content: `欢迎，${info.name || '同学'}` })
      await loadAll()
    } catch (e) {
      Dialog.alert({ title: '登录失败', content: String(e), })
    } finally {
      setLogging(false)
    }
  }

  const runDiagnose = async () => {
    Toast.show({ content: '正在扫描 10 秒，请稍候…', duration: 2000 })
    try {
      const r = await api.bleDiagnose()
      const statusText =
        r.status === 0 ? '正常' : r.status === 1 ? '蓝牙权限未授予' : r.status === 2 ? '蓝牙未开启' : '设备不支持'
      const devices = r.devices ?? []
      const beacons = devices.filter((d) => d.isIBeacon === true)
      const school = beacons.filter(
        (d) => String(d.uuid ?? '').toLowerCase() === '17320508-0756-8877-2935-274463415059'
      )
      Dialog.alert({
        title: `蓝牙诊断（${devices.length} 个设备）`,
        content: (
          <div style={{ fontSize: 12, lineHeight: 1.7 }}>
            <div>状态：{statusText}</div>
            <div>iBeacon 数量：{beacons.length}</div>
            <div>学校信标数量：{school.length}</div>
            <div style={{ marginTop: 8, maxHeight: 260, overflow: 'auto', color: 'var(--jm-ink-2)' }}>
              {devices.length === 0 ? (
                <div>未扫描到任何蓝牙设备</div>
              ) : (
                devices.slice(0, 20).map((d, i) => (
                  <div key={i} style={{ borderTop: i ? '1px dashed var(--jm-line)' : undefined, padding: '4px 0' }}>
                    {String(d.name || '(无名)')} / {String(d.address || '-')} · {String(d.rssi)}dBm
                    {d.isIBeacon === true ? ' · iBeacon' : ''}
                    {d.uuid ? ` · ${String(d.uuid)}&${String(d.major)}&${String(d.minor)}` : ''}
                    {d.mfrIds ? ` · mfr ${String(d.mfrIds)}` : ''}
                  </div>
                ))
              )}
            </div>
            <div style={{ marginTop: 8, color: 'var(--jm-ink-3)' }}>
              结果用于排查教室信标；学校信标数量 &gt; 0 才能打卡教学楼
            </div>
          </div>
        ),
        confirmText: '知道了'
      })
    } catch (e) {
      Dialog.alert({ title: '诊断失败', content: String(e) })
    }
  }

  const requestBle = async () => {
    try {
      const r = await api.bleRequestPermission()
      if (r === 0) Toast.show({ content: '蓝牙权限已开启' })
      else Toast.show({ content: '请在弹窗中允许「附近的设备」', duration: 2500 })
      setTimeout(() => {
        api.bleStatus().then(setBleState).catch(() => {})
      }, 1500)
    } catch (e) {
      Toast.show({ content: String(e) })
    }
  }

  const punch = async () => {
    if (punching) return
    // 打卡前检查蓝牙：教室教学楼定位依赖信标扫描
    try {
      const st = await api.bleStatus()
      setBleState(st)
      if (st === 1) {
        const go = await Dialog.confirm({
          title: '需要蓝牙权限',
          content:
            '教室打卡需要用蓝牙信标识别教学楼。是否现在授权？不授权也能打卡，但只能记录「在校」。',
          confirmText: '去授权',
          cancelText: '先用 GPS'
        })
        if (go) {
          await api.bleRequestPermission()
          Toast.show({ content: '请在弹窗中允许「附近的设备」，然后重新打卡', duration: 3000 })
          setTimeout(() => api.bleStatus().then(setBleState).catch(() => {}), 1500)
          return
        }
      } else if (st === 2) {
        const go = await Dialog.confirm({
          title: '蓝牙未开启',
          content:
            '教室打卡需要用蓝牙信标识别教学楼。请开启蓝牙后重试。继续将以 GPS 定位，显示「在校」。',
          confirmText: '去开蓝牙',
          cancelText: '继续打卡'
        })
        if (go) return
      }
    } catch {
      /* 状态检查失败不阻断打卡 */
    }
    setPunching(true)
    try {
      const r = await api.kqPunch()
      let tip = r?.mode ? `打卡成功（${r.mode}）` : '打卡成功'
      if (r?.mode === 'GPS' && typeof r.bleTotal === 'number') {
        // 走 GPS 时说明蓝牙没命中：显示诊断帮助排查教室定位
        tip += r.bleStatus === 1
          ? '：蓝牙权限未授予，无法识别教学楼'
          : r.bleStatus === 2
            ? '：蓝牙未开启，无法识别教学楼'
            : r.bleTotal === 0
              ? '：未扫描到任何蓝牙设备'
              : r.bleSchool === 0
                ? `：扫到 ${r.bleTotal} 个蓝牙设备，无学校信标`
                : ''
      }
      Toast.show({ content: tip, duration: 3000 })
      setRecords(await api.kqToday())
      void r
    } catch (e) {
      const msg = String(e)
      const denied = msg.startsWith('__denied__')
      const timeout = msg.startsWith('__timeout__')
      const text = msg.replace(/^__(denied|timeout)__\s*/, '').split('|')[0]
      const confirmed = await Dialog.confirm({
        title: '定位失败',
        content: text,
        confirmText: '重试',
        cancelText: '关闭'
      })
      if (confirmed && (denied || timeout)) punch()
    } finally {
      setPunching(false)
    }
  }

  const openRecords = () => navigate('/kq/records')

  const unbind = async () => {
    const r = await Dialog.confirm({
      title: '解绑考勤',
      content: '将清除本机保存的考勤凭证和记住的账号密码，需要重新登录。确定解绑？',
      confirmText: '解绑',
      cancelText: '取消'
    })
    if (!r) return
    await api.kqLogout()
    await api.storeSet('kq_auth', null)
    setUsername('')
    setPassword('')
    setRemember(false)
    setProfile(null)
    setRecords([])
    setAuthed(false)
    Toast.show({ content: '已解绑' })
  }

  return (
    <SubPage
      title="打卡考勤"
      right={
        authed ? (
          <a className="jm-nav-action" onClick={unbind}>
            解绑
          </a>
        ) : null
      }
    >
      {authed === null && loading ? (
        <div style={{ display: 'flex', justifyContent: 'center', padding: 40 }}>
          <SpinLoading style={{ '--size': '28px' }} />
        </div>
      ) : null}

      {authed === false ? (
        <Card title="考勤登录" style={{ borderRadius: 'var(--jm-radius-card)' }}>
          <div className="jm-field-label" style={{ marginTop: 4 }}>
            账号
          </div>
          <Input value={username} onChange={setUsername} placeholder="学号 / 考勤账号" clearable />
          <div className="jm-field-label" style={{ marginTop: 12 }}>
            密码
          </div>
          <Input type="password" value={password} onChange={setPassword} placeholder="密码" />
          <List style={{ marginTop: 8, borderRadius: 10, overflow: 'hidden' }}>
            <List.Item extra={<Switch checked={remember} onChange={setRemember} />}>
              <span style={{ fontSize: 13 }}>记住密码（仅保存在本机）</span>
            </List.Item>
          </List>
          <Button block color="primary" size="large" style={{ marginTop: 12 }} loading={logging} onClick={login}>
            登录
          </Button>
        </Card>
      ) : null}

      {authed ? (
        <>
          <Card style={{ borderRadius: 'var(--jm-radius-card)' }}>
            <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', padding: '8px 0' }}>
              <div style={{ fontSize: 14, fontWeight: 600 }}>{profile?.name || '已登录'}</div>
              <div style={{ marginTop: 2, fontSize: 12, color: 'var(--jm-ink-2)' }}>
                {[profile?.academy, profile?.className].filter(Boolean).join(' · ')}
              </div>
              <div
                style={{
                  marginTop: 14,
                  fontSize: 12,
                  display: 'flex',
                  alignItems: 'center',
                  gap: 8,
                  flexWrap: 'wrap',
                  justifyContent: 'center'
                }}
              >
                {bleState === 0 ? (
                  <span style={{ color: 'var(--jm-ok)' }}>● 教学楼蓝牙定位已就绪</span>
                ) : bleState === 1 ? (
                  <span style={{ color: 'var(--jm-danger)' }}>● 蓝牙权限未授予</span>
                ) : bleState === 2 ? (
                  <span style={{ color: 'var(--jm-danger)' }}>● 蓝牙未开启，教室定位不可用</span>
                ) : bleState === 3 ? (
                  <span style={{ color: 'var(--jm-ink-3)' }}>● 设备不支持蓝牙定位</span>
                ) : (
                  <span style={{ color: 'var(--jm-ink-3)' }}>● 蓝牙状态未知</span>
                )}
                {bleState === 1 ? <a className="jm-nav-action" onClick={requestBle}>去授权</a> : null}
                <a className="jm-nav-action" onClick={runDiagnose}>蓝牙诊断</a>
              </div>
              <button
                type="button"
                disabled={punching}
                onClick={punch}
                style={{
                  width: 140, height: 140, borderRadius: '50%',
                  marginTop: 20, marginBottom: 8,
                  background: punching
                    ? 'var(--jm-brand-tint)'
                    : 'radial-gradient(circle at 35% 35%, #2a7bd0, var(--jm-brand))',
                  border: '4px solid var(--jm-brand-soft)',
                  color: '#fff', fontSize: 20, fontWeight: 700,
                  cursor: punching ? 'wait' : 'pointer',
                  boxShadow: '0 6px 24px rgba(0,93,172,.3), inset 0 2px 8px rgba(255,255,255,.15)',
                  display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center',
                  gap: 2, transition: 'transform .15s', transform: punching ? 'scale(.95)' : 'scale(1)',
                }}
              >
                {punching ? <SpinLoading style={{ '--size': '24px', '--color': '#fff' }} /> : <span>打 卡</span>}
              </button>
            </div>
            {/* 打卡入口保留本地的圆形大按钮；这里只补远程的「查看完整打卡记录」入口 */}
            <Button
              block
              color="default"
              fill="outline"
              style={{ marginTop: 12 }}
              onClick={openRecords}
            >
              查看完整打卡记录
            </Button>
          </Card>

          {records.length === 0 ? (
            <ErrorBlock
              status="empty"
              title="今天还没有签到记录"
              style={{ '--image-height': '56px' } as CSSProperties}
            />
          ) : (
          <List
            header="签到记录"
            style={{ marginTop: 14, borderRadius: 'var(--jm-radius-card)', overflow: 'hidden' }}
          >
            {records.map((r, i) => (
              <List.Item
                key={i}
                prefix={
                  <IconTile size={28} tone="muted">
                    <ClockIcon size={16} />
                  </IconTile>
                }
                description={
                  <>
                    {r.position ? <div>{r.position}</div> : null}
                    <div style={{ color: 'var(--jm-ink-3)' }}>{r.time || ''}</div>
                  </>
                }
              >
                {r.title || r.typeName || '签到'}
              </List.Item>
            ))}
          </List>
          )}
        </>
      ) : null}
    </SubPage>
  )
}
