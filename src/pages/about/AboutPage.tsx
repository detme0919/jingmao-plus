import { useEffect, useState } from 'react'
import { Card, List } from 'antd-mobile'
import SubPage from '@/components/SubPage'
import { api } from '@/api'

/** 关于经贸+ */
export default function AboutPage() {
  const [version, setVersion] = useState('…')

  useEffect(() => {
    api
      .appInfo()
      .then((info) => setVersion(info.version))
      .catch(() => setVersion('1.0.4-fix5'))
  }, [])

  return (
    <SubPage title="关于经贸+">
      <Card style={{ borderRadius: 'var(--jm-radius-card)' }}>
        <div style={{ textAlign: 'center', padding: '16px 0' }}>
          <img src="/school-logo.png" alt="经贸+" style={{ width: 80, height: 80, borderRadius: 20 }} />
          <div style={{ marginTop: 14, fontWeight: 700, fontSize: 20, color: 'var(--jm-brand)' }}>经贸+</div>
          <div style={{ marginTop: 4, fontSize: 13, color: 'var(--jm-ink-3)' }}>
            河南经贸职业学院 · 个人校园工具
          </div>
          <div style={{ marginTop: 4, fontSize: 12, color: 'var(--jm-ink-3)' }}>
            v{version}
          </div>
        </div>
      </Card>

      <List style={{ marginTop: 12, borderRadius: 'var(--jm-radius-card)', overflow: 'hidden' }}>
        <List.Item
          prefix="🐙"
          arrow
          clickable
          extra="detme0919"
          onClick={() => window.open('https://github.com/detme0919/jingmao-plus', '_blank')}
        >
          GitHub 仓库
        </List.Item>
        <List.Item
          prefix="📋"
          arrow
          clickable
          extra="CC BY-NC-SA 4.0"
          onClick={() => window.open('https://github.com/detme0919/jingmao-plus/blob/main/LICENSE', '_blank')}
        >
          开源许可证
        </List.Item>
      </List>

      <Card
        title="说明"
        style={{ marginTop: 12, borderRadius: 'var(--jm-radius-card)' }}
      >
        <div style={{ fontSize: 13, lineHeight: 2, color: 'var(--jm-ink-2)' }}>
          <p style={{ margin: 0 }}>本应用为个人开发的开源工具，非学校官方应用。</p>
          <p style={{ margin: 0 }}>课表数据来自学校公众号；出校登记、打卡考勤需要你本人登录。</p>
          <p style={{ margin: 0 }}>打卡、发起离校申请均为真实操作，以学校系统记录为准。</p>
          <p style={{ margin: 0 }}>考勤密码仅在勾选「记住密码」时保存在本机私有目录。</p>
        </div>
      </Card>
    </SubPage>
  )
}
