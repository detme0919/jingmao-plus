import { useEffect, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import type { ReactNode } from 'react'
import { List, Selector, Switch, Toast, type SelectorOption } from 'antd-mobile'
import SubPage from '@/components/SubPage'
import { AutoThemeIcon, DatabaseIcon, IconTile, MoonIcon, SunIcon } from '@/components/icons'
import { SCHEME_OPTIONS, useThemeStore, type SchemeMode } from '@/store/theme'
import { api } from '@/api'

const SCHEME_ICON: Record<SchemeMode, ReactNode> = {
  system: <AutoThemeIcon size={17} />,
  light: <SunIcon size={17} />,
  dark: <MoonIcon size={17} />
}

const SCHEME_SELECTOR_OPTIONS: SelectorOption<SchemeMode>[] = SCHEME_OPTIONS.map((o) => ({
  value: o.value,
  label: (
    <span className="jm-theme-opt">
      {SCHEME_ICON[o.value]}
      <span>{o.label}</span>
    </span>
  )
}))

/** 设置（二级页）：主题明暗切换 + 登录凭据 + 数据管理入口 */
export default function SettingsPage() {
  const navigate = useNavigate()
  const scheme = useThemeStore((s) => s.scheme)
  const setScheme = useThemeStore((s) => s.setScheme)
  const [remember, setRemember] = useState(false)
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    api.storeGet<boolean>('remember_unified').then((v) => setRemember(v === true)).catch(() => {})
  }, [])

  const toggleRemember = async (value: boolean) => {
    if (busy) return
    setBusy(true)
    try {
      await api.storeSet('remember_unified', value)
      if (!value) {
        await api.storeSet('cas_cred', null)
        await api.storeSet('kq_cred', null)
      }
      setRemember(value)
      Toast.show({ content: value ? '下次统一认证登录时将记住凭据' : '已关闭，已清除记住的账号密码' })
    } catch (e) {
      Toast.show({ content: String(e) })
    } finally {
      setBusy(false)
    }
  }

  return (
    <SubPage title="设置">
      <div className="app-card jm-theme-card">
        <div className="jm-theme-head">
          <IconTile>{SCHEME_ICON[scheme]}</IconTile>
          <div className="jm-theme-text">
            <div className="jm-theme-title">主题</div>
            <div className="jm-theme-desc">跟随系统时随手机深色模式自动切换</div>
          </div>
        </div>
        <Selector
          className="jm-theme-selector"
          columns={3}
          options={SCHEME_SELECTOR_OPTIONS}
          value={[scheme]}
          showCheckMark={false}
          onChange={(val) => {
            const next = val[0]
            if (next) setScheme(next as SchemeMode)
          }}
        />
      </div>

      <List
        header="数据"
        style={{ marginTop: 20, borderRadius: 'var(--jm-radius-card)', overflow: 'hidden' }}
      >
        <List.Item
          prefix="🔐"
          description="仅在本机保存统一认证密码，用于请假直连与考勤自动登录；默认关闭，共用设备请勿开启。"
          extra={<Switch checked={remember} disabled={busy} onChange={toggleRemember} />}
        >
          记住统一认证凭据
        </List.Item>
        <List.Item
          prefix={
            <IconTile>
              <DatabaseIcon size={18} />
            </IconTile>
          }
          description="圆环查看本机数据占用，勾选并一键清理"
          arrow
          clickable
          onClick={() => navigate('/settings/data')}
        >
          数据管理
        </List.Item>
      </List>
    </SubPage>
  )
}