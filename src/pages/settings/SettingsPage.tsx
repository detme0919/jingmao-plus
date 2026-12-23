import { useEffect, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { List, Switch, Toast } from 'antd-mobile'
import SubPage from '@/components/SubPage'
import { api } from '@/api'

/** 设置（二级页）：登录与数据管理入口 */
export default function SettingsPage() {
  const navigate = useNavigate()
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
      <List style={{ borderRadius: 'var(--jm-radius-card)', overflow: 'hidden' }}>
        <List.Item
          prefix="🔐"
          description="仅在本机保存统一认证密码，用于请假直连与考勤自动登录；默认关闭，共用设备请勿开启。"
          extra={<Switch checked={remember} disabled={busy} onChange={toggleRemember} />}
        >
          记住统一认证凭据
        </List.Item>
        <List.Item
          prefix="🗂️"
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
