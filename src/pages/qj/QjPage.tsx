import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { Button, Card, Dialog, ErrorBlock, Input, List, PullToRefresh, SafeArea, SpinLoading, Tag, Toast } from 'antd-mobile'
import { useNavigate } from 'react-router-dom'
import SubPage from '@/components/SubPage'
import { api } from '@/api'
import { storeApi } from '@/api/store'
import type { QjRecord } from '@/types'

const fmtDays = (d: number) => (Number.isInteger(d) ? String(d) : String(parseFloat(d.toFixed(1))))

const auditColor = (r: QjRecord): 'default' | 'warning' | 'success' | 'danger' => {
  if (r.returned || /不通过|驳回|不同意/.test(r.audit)) return 'danger'
  if (/通过|同意/.test(r.audit)) return 'success'
  if (/待|审核中|审批/.test(r.audit)) return 'warning'
  return 'default'
}

const isCredError = (msg: string) => /尚未保存|账号或密码|验证码/.test(msg)
const isSessionError = (msg: string) => /403|会话建立失败|CAPTCHA_REQUIRED/.test(msg)

export default function QjPage() {
  const navigate = useNavigate()
  const [records, setRecords] = useState<QjRecord[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [needLogin, setNeedLogin] = useState(false)
  const [needCaptcha, setNeedCaptcha] = useState(false)
  const [captcha, setCaptcha] = useState('')
  const [capCode, setCapCode] = useState('')
  const [capBusy, setCapBusy] = useState(false)
  const [recalling, setRecalling] = useState('')
  const [recallUnknown, setRecallUnknown] = useState('')
  const [sessionDead, setSessionDead] = useState(false)
  const seqRef = useRef(0)

  const load = async () => {
    const seq = ++seqRef.current
    setLoading(true)
    try {
      const list = await api.qjRecords()
      if (seq !== seqRef.current) return
      setRecords(list)
      setError('')
      setNeedLogin(false)
      setNeedCaptcha(false)
      setSessionDead(false)
    } catch (e) {
      if (seq !== seqRef.current) return
      const msg = String(e)
      if (msg.includes('CAPTCHA_REQUIRED')) {
        setError('')
        setNeedLogin(false)
        setSessionDead(false)
        setNeedCaptcha(true)
        refreshCaptcha()
        return
      }
      setError(msg)
      setNeedLogin(isCredError(msg))
      setSessionDead(isSessionError(msg) && !isCredError(msg))
    } finally {
      if (seq === seqRef.current) setLoading(false)
    }
  }

  useEffect(() => { load() }, [])

  const refreshCaptcha = () => {
    api.qjLoginStart()
      .then((r) => { if (r.needCaptcha) setCaptcha(r.image); else { setNeedCaptcha(false); load() } })
      .catch((e) => setError(String(e)))
  }

  const submitCaptcha = async () => {
    if (capBusy) return
    if (!capCode.trim()) { Toast.show({ content: '请输入验证码' }); return }
    setCapBusy(true)
    try {
      await api.qjLoginCaptcha(capCode.trim())
      Toast.show({ content: '登录成功' })
      setNeedCaptcha(false); setCaptcha(''); setCapCode('')
      load()
    } catch (e) {
      Toast.show({ content: String(e), duration: 2500 })
      refreshCaptcha()
    } finally { setCapBusy(false) }
  }

  const doLogin = async () => {
    try {
      const record = await api.casOpenLogin(true)
      if (record && record.token) await storeApi.setLoginToken(record)
      Toast.show({ content: '登录成功' })
      load()
    } catch (e) {
      const msg = String(e)
      if (msg !== '__cancelled__' && msg !== '__active__')
        Dialog.alert({ title: '登录失败', content: msg })
    }
  }

  const recall = async (r: QjRecord) => {
    if (recalling || recallUnknown === r.sqbh) return
    const ok = await Dialog.confirm({
      title: '撤回申请', content: `撤回「${r.leaveType}」这条申请？`, confirmText: '撤回', cancelText: '取消'
    })
    if (!ok) return
    setRecalling(r.sqbh)
    try {
      await api.qjRecall(r.sqbh)
      Toast.show({ content: '已撤回' })
      load()
    } catch (e) {
      const message = String(e)
      if (message.includes('结果不确定')) setRecallUnknown(r.sqbh)
      Dialog.alert({ title: message.includes('结果不确定') ? '撤回结果待确认' : '撤回失败', content: message })
    } finally { setRecalling('') }
  }

  const dateRange = (r: QjRecord) => {
    const b = r.beginTime ? ` ${r.beginTime}` : ''
    const e = r.endTime ? ` ${r.endTime}` : ''
    return r.beginDate === r.endDate ? `${r.beginDate}${b} ~${e}` : `${r.beginDate}${b} ~ ${r.endDate}${e}`
  }

  return (
    <SubPage
      title="学生请假"
      backTo="/"
      right={<a className="jm-nav-action" onClick={() => navigate('/qj/apply')}>发起申请</a>}
    >
      {loading && records.length === 0 && !error ? (
        <div style={{ display: 'flex', justifyContent: 'center', padding: 40 }}>
          <SpinLoading style={{ '--size': '28px' }} />
        </div>
      ) : null}

      {error && !needLogin && !needCaptcha ? (
        <ErrorBlock status="disconnected" title="加载失败" description={error} style={{ '--image-height': '56px' } as CSSProperties} />
      ) : null}

      {needLogin ? (
        <Card style={{ borderRadius: 'var(--jm-radius-card)' }}>
          <div style={{ fontSize: 13, lineHeight: 1.7, color: 'var(--jm-ink-2)' }}>
            请假记录需要用统一认证账号密码直连学校查询。默认仅在本次应用运行期间保留；如需重启后继续使用，可在设置中开启「记住统一认证凭据」。
            {error ? <div style={{ marginTop: 6, color: 'var(--jm-danger)', fontSize: 12 }}>{error}</div> : null}
          </div>
          <Button block color="primary" style={{ marginTop: 12 }} onClick={doLogin}>统一认证登录</Button>
        </Card>
      ) : null}

      {needCaptcha ? (
        <Card style={{ borderRadius: 'var(--jm-radius-card)' }}>
          <div style={{ fontSize: 13, lineHeight: 1.7, color: 'var(--jm-ink-2)' }}>
            学校统一认证需要图形验证码，输入图中字符完成登录
          </div>
          {captcha ? (
            <img src={captcha} alt="验证码" onClick={refreshCaptcha}
              style={{ display: 'block', margin: '12px auto 4px', height: 56, borderRadius: 8, cursor: 'pointer' }} />
          ) : null}
          <Input value={capCode} onChange={setCapCode} placeholder="验证码（点击图片可刷新）" maxLength={6} clearable />
          <Button block color="primary" style={{ marginTop: 12 }} loading={capBusy} onClick={submitCaptcha}>确认登录</Button>
        </Card>
      ) : null}

      {sessionDead ? (
        <Card style={{ borderRadius: 'var(--jm-radius-card)' }}>
          <div style={{ fontSize: 13, lineHeight: 1.7, color: 'var(--jm-ink-2)' }}>
            学校请假系统的业务接口暂时限制了非微信渠道的访问。可以打开学校完整申请表，填写证明材料并提交。
          </div>
          <Button block color="primary" style={{ marginTop: 12 }} onClick={() => navigate('/school?target=qj')}>
            打开学校原生页面
          </Button>
        </Card>
      ) : null}

      {!error && !needLogin && !needCaptcha && !sessionDead ? (
        <PullToRefresh onRefresh={load}>
          {records.length === 0 && !loading ? (
            <ErrorBlock status="empty" title="暂无请假记录" style={{ '--image-height': '72px' } as CSSProperties} />
          ) : null}
          <List style={{ borderRadius: 'var(--jm-radius-card)', overflow: 'hidden' }}>
            {records.map((r) => (
              <List.Item key={r.sqbh || `${r.beginDate}${r.beginTime}`}
                extra={
                  <span style={{ display: 'inline-flex', alignItems: 'center', gap: 8 }}>
                    {/待|审核中|草稿/.test(r.audit) && r.sqbh ? (
                      <a className="jm-nav-action" style={{ color: 'var(--jm-ink-2)' }} onClick={() => recall(r)}>
                        {recallUnknown === r.sqbh ? '结果待确认' : recalling === r.sqbh ? '撤回中…' : '撤回'}
                      </a>
                    ) : null}
                    <Tag color={auditColor(r)} fill="outline">{r.audit || '-'}</Tag>
                  </span>
                }
                description={
                  <>
                    <div>{dateRange(r)} · {fmtDays(r.days)}天</div>
                    <div style={{ color: 'var(--jm-ink-3)' }}>{r.reason || '（无事由）'}</div>
                    <div style={{ color: 'var(--jm-ink-3)' }}>
                      申请 {r.applyDate || '-'}{r.cancelStatus ? ` · ${r.cancelStatus}` : ''}
                    </div>
                  </>
                }
              >
                {r.leaveType || '请假'}
                {r.nature ? <span style={{ fontSize: 12, color: 'var(--jm-ink-3)' }}>（{r.nature}）</span> : null}
              </List.Item>
            ))}
          </List>
        </PullToRefresh>
      ) : null}

      {!sessionDead ? (
        <div style={{ marginTop: 16 }}>
          <Button block color="primary" size="large" onClick={() => navigate('/qj/apply')}>发起请假申请</Button>
          <Button block fill="outline" style={{ marginTop: 8 }} onClick={() => navigate('/school?target=qj')}>
            学校完整申请表
          </Button>
          <SafeArea position="bottom" />
        </div>
      ) : null}
    </SubPage>
  )
}
