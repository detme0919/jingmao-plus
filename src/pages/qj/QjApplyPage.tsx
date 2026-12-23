import { useEffect, useMemo, useRef, useState, type CSSProperties } from 'react'
import { useNavigate } from 'react-router-dom'
import { Button, DatePicker, Dialog, ErrorBlock, Input, Picker, TextArea, Toast } from 'antd-mobile'
import SubPage from '@/components/SubPage'
import { api } from '@/api'
import type { QjDicts } from '@/types'

const pad = (n: number) => String(n).padStart(2, '0')
const dayStr = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
const hourCol = Array.from({ length: 24 }, (_, h) => pad(h))
const minuteCol = Array.from({ length: 60 }, (_, m) => pad(m))

/** 发起请假申请（学生请假 · ehall） */
export default function QjApplyPage() {
  const navigate = useNavigate()
  const [dicts, setDicts] = useState<QjDicts | null>(null)
  const [dictError, setDictError] = useState('')
  const [canApply, setCanApply] = useState<boolean | null>(null)
  const [qjlxIdx, setQjlxIdx] = useState(0)
  const [qjxzIdx, setQjxzIdx] = useState(0)
  const [startDate, setStartDate] = useState('')
  const [startTime, setStartTime] = useState('')
  const [endDate, setEndDate] = useState('')
  const [endTime, setEndTime] = useState('')
  const [reason, setReason] = useState('')
  const [phone, setPhone] = useState('')
  const [submitting, setSubmitting] = useState(false)
  const [uncertain, setUncertain] = useState(false)
  const [materials, setMaterials] = useState<Array<{ name: string; size: number }>>([])
  const [materialToken, setMaterialToken] = useState('')
  const [uploading, setUploading] = useState(false)
  const [materialError, setMaterialError] = useState('')
  const fileInput = useRef<HTMLInputElement>(null)

  useEffect(() => {
    api
      .qjDicts()
      .then(setDicts)
      .catch((e) => setDictError(String(e)))
    api
      .qjCanApply()
      .then((ok) => setCanApply(ok))
      .catch(() => setCanApply(null))
  }, [])

  // 默认时间：开始 = 下一个 15 分钟整，结束 = 次日同一时间
  useMemo(() => {
    const now = new Date()
    const start = new Date(now.getTime() + 15 * 60000)
    start.setSeconds(0, 0)
    start.setMinutes(Math.floor(start.getMinutes() / 15) * 15)
    const end = new Date(start.getTime() + 24 * 3600 * 1000)
    setStartDate(dayStr(start))
    setStartTime(`${pad(start.getHours())}:${pad(start.getMinutes())}`)
    setEndDate(dayStr(end))
    setEndTime(`${pad(end.getHours())}:${pad(end.getMinutes())}`)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const typeCols = useMemo(
    () => [(dicts?.leaveTypes ?? []).map((t) => t.name)],
    [dicts]
  )
  const natureCols = useMemo(
    () => [(dicts?.natures ?? []).map((t) => t.name)],
    [dicts]
  )

  const validate = (): string => {
    if (!dicts || dicts.leaveTypes.length === 0) return '请假类型加载失败，请返回重试'
    if (!dicts.natures || dicts.natures.length === 0) return '请假性质加载失败，请返回重试'
    if (!dicts.leaveTypes[qjlxIdx] || !dicts.natures[qjxzIdx]) return '请选择请假类型和性质'
    if (!startDate || !startTime || !endDate || !endTime) return '请选择完整的请假时间'
    const start = new Date(`${startDate} ${startTime}`.replace(/-/g, '/')).getTime()
    const end = new Date(`${endDate} ${endTime}`.replace(/-/g, '/')).getTime()
    if (!(end > start)) return '结束时间必须晚于开始时间'
    const now = Date.now()
    if (start <= now) return '开始时间需晚于当前时间'
    if (!reason.trim()) return '请输入请假事由'
    if (reason.trim().length > 3000) return '请假事由最多 3000 字'
    if (!/^1\d{10}$/.test(phone.trim())) return '请输入正确的 11 位手机号'
    return ''
  }

  const readFile = (file: File): Promise<string> => new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const result = String(reader.result)
      resolve(result.slice(result.indexOf(',') + 1))
    }
    reader.onerror = () => reject(new Error(`无法读取 ${file.name}`))
    reader.readAsDataURL(file)
  })

  const uploadMaterials = async (files: File[]) => {
    if (uploading || submitting || uncertain || files.length === 0) return
    if (materials.length + files.length > 9) {
      setMaterialError('证明材料最多上传 9 张图片')
      return
    }
    const invalid = files.find((file) => {
      const type = file.type === 'image/x-ms-bmp' ? 'image/bmp' : file.type
      return !['image/jpeg', 'image/png', 'image/gif', 'image/bmp'].includes(type) || file.size >= 5000 * 1024
    })
    if (invalid) {
      setMaterialError(`${invalid.name}：仅支持小于 5000 KB 的 JPG、PNG、GIF、BMP 图片`)
      return
    }
    setMaterialError('')
    setUploading(true)
    let token = materialToken
    try {
      for (const file of files) {
        const mimeType = file.type === 'image/x-ms-bmp' ? 'image/bmp' : file.type
        token = await api.qjUploadMaterial(file.name, mimeType, await readFile(file), token)
        setMaterialToken(token)
        setMaterials((current) => [...current, { name: file.name, size: file.size }])
      }
    } catch (e) {
      setMaterialError(String(e))
    } finally {
      setUploading(false)
    }
  }

  const submit = async () => {
    if (submitting || uploading || uncertain) return
    const err = validate()
    if (err) {
      Toast.show({ content: err, duration: 2200 })
      return
    }
    if (!dicts) return
    const t = dicts.leaveTypes[qjlxIdx]
    const n = dicts.natures[qjxzIdx]
    if (!t || !n) {
      Toast.show({ content: '请选择请假类型和性质' })
      return
    }
    const r = await Dialog.confirm({
      title: '确认提交',
      content: (
        <div>
          {t.name} · {n.name}
          <br />
          {startDate} {startTime} 至 {endDate} {endTime}
          <br />
          事由：{reason.trim()}
          <br />
          证明材料：{materials.length} 张图片
        </div>
      ),
      confirmText: '提交',
      cancelText: '再看看'
    })
    if (!r) return
    setSubmitting(true)
    try {
      await api.qjApply({
        qjlx: t.id,
        qjlxName: t.name,
        qjxz: n.id,
        qjxzName: n.name,
        startDate,
        startTime,
        endDate,
        endTime,
        reason: reason.trim(),
        phone: phone.trim(),
        zmcl: materialToken
      })
      Toast.show({ content: '提交成功' })
      setTimeout(() => navigate('/qj', { replace: true }), 900)
    } catch (e) {
      const message = String(e)
      setUncertain(message.includes('结果不确定'))
      Dialog.alert({ title: message.includes('结果不确定') ? '提交结果待确认' : '提交失败', content: message })
    } finally {
      setSubmitting(false)
    }
  }

  const dateFmt = (v: string) => (v ? new Date(v.replace(/-/g, '/')) : undefined)

  if (dictError) {
    return (
      <SubPage title="发起请假" backTo="/qj">
        <ErrorBlock
          status="disconnected"
          title="加载失败"
          description={dictError}
          style={{ '--image-height': '56px' } as CSSProperties}
        />
      </SubPage>
    )
  }
  if (canApply === false) {
    return (
      <SubPage title="发起请假" backTo="/qj">
        <ErrorBlock
          status="empty"
          title="当前不可发起请假"
          description="可能已有进行中的申请或不在允许申请的时间段"
          style={{ '--image-height': '72px' } as CSSProperties}
        />
      </SubPage>
    )
  }

  return (
    <SubPage title="发起请假" backTo="/qj">
      {!dicts ? (
        <div className="jm-tip">加载中…</div>
      ) : (
        <div className="app-card" style={{ padding: 20 }}>
          <div className="jm-field-label">请假类型</div>
          <Picker
            columns={typeCols}
            value={[dicts.leaveTypes[qjlxIdx]?.name]}
            onConfirm={(v) => setQjlxIdx(dicts.leaveTypes.findIndex((t) => t.name === v[0]))}
          >
            {(_, actions) => (
              <div className="jm-picker-value" onClick={() => actions.open()}>
                {dicts.leaveTypes[qjlxIdx]?.name ?? '请选择'}
              </div>
            )}
          </Picker>

          <div className="jm-field-label" style={{ marginTop: 12 }}>
            请假性质
          </div>
          <Picker
            columns={natureCols}
            value={[dicts.natures[qjxzIdx]?.name]}
            onConfirm={(v) => setQjxzIdx(dicts.natures.findIndex((t) => t.name === v[0]))}
          >
            {(_, actions) => (
              <div className="jm-picker-value" onClick={() => actions.open()}>
                {dicts.natures[qjxzIdx]?.name ?? '请选择'}
              </div>
            )}
          </Picker>

          <div className="jm-time-row">
            <div style={{ flex: 1 }}>
              <div className="jm-field-label">开始日期</div>
              <DatePicker
                value={dateFmt(startDate)}
                min={new Date()}
                max={new Date(Date.now() + 30 * 86400000)}
                onConfirm={(v) => setStartDate(dayStr(v))}
              >
                {(_, actions) => (
                  <div className="jm-picker-value" onClick={() => actions.open()}>
                    {startDate || '选择日期'}
                  </div>
                )}
              </DatePicker>
            </div>
            <div style={{ flex: 1 }}>
              <div className="jm-field-label">开始时间</div>
              <Picker
                columns={[hourCol, minuteCol]}
                value={startTime.split(':')}
                onConfirm={(v) => setStartTime(`${v[0]}:${v[1]}`)}
              >
                {(_, actions) => (
                  <div className="jm-picker-value" onClick={() => actions.open()}>
                    {startTime || '--:--'}
                  </div>
                )}
              </Picker>
            </div>
          </div>

          <div className="jm-time-row">
            <div style={{ flex: 1 }}>
              <div className="jm-field-label">结束日期</div>
              <DatePicker
                value={dateFmt(endDate)}
                min={new Date()}
                max={new Date(Date.now() + 30 * 86400000)}
                onConfirm={(v) => setEndDate(dayStr(v))}
              >
                {(_, actions) => (
                  <div className="jm-picker-value" onClick={() => actions.open()}>
                    {endDate || '选择日期'}
                  </div>
                )}
              </DatePicker>
            </div>
            <div style={{ flex: 1 }}>
              <div className="jm-field-label">结束时间</div>
              <Picker
                columns={[hourCol, minuteCol]}
                value={endTime.split(':')}
                onConfirm={(v) => setEndTime(`${v[0]}:${v[1]}`)}
              >
                {(_, actions) => (
                  <div className="jm-picker-value" onClick={() => actions.open()}>
                    {endTime || '--:--'}
                  </div>
                )}
              </Picker>
            </div>
          </div>

          <div className="jm-field-label" style={{ marginTop: 12 }}>
            手机号
          </div>
          <Input value={phone} onChange={setPhone} placeholder="用于学校联系" maxLength={11} type="number" />

          <div className="jm-field-label" style={{ marginTop: 12 }}>
            请假事由
          </div>
          <TextArea value={reason} onChange={setReason} placeholder="请简述请假事由" maxLength={3000} rows={3} />

          <div className="jm-field-label" style={{ marginTop: 12 }}>
            证明材料
          </div>
          <div className="jm-tip" style={{ marginBottom: 8 }}>
            最多 9 张，每张小于 5000 KB，支持 JPG、PNG、GIF、BMP。上传成功后随请假申请一起提交。
          </div>
          <input
            ref={fileInput}
            type="file"
            accept="image/jpeg,image/png,image/gif,image/bmp,image/x-ms-bmp"
            multiple
            hidden
            disabled={uploading || submitting || uncertain || materials.length >= 9}
            onChange={(e) => {
              const files = Array.from(e.currentTarget.files ?? [])
              e.currentTarget.value = ''
              void uploadMaterials(files)
            }}
          />
          <Button
            block
            fill="outline"
            loading={uploading}
            disabled={submitting || uncertain || materials.length >= 9}
            onClick={() => fileInput.current?.click()}
          >
            {materials.length >= 9 ? '已达 9 张上限' : uploading ? '正在上传证明材料…' : '选择并上传图片'}
          </Button>
          {materials.length > 0 ? (
            <div style={{ marginTop: 8, display: 'grid', gap: 6 }}>
              {materials.map((file, index) => (
                <div key={`${file.name}-${index}`} style={{ display: 'flex', justifyContent: 'space-between', gap: 12, fontSize: 13 }}>
                  <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{file.name}</span>
                  <span style={{ color: 'var(--jm-success, #198754)', whiteSpace: 'nowrap' }}>已上传 · {(file.size / 1024).toFixed(0)} KB</span>
                </div>
              ))}
            </div>
          ) : null}
          {materialError ? (
            <div role="alert" style={{ marginTop: 8, fontSize: 12, color: 'var(--adm-color-danger, #ff3141)' }}>{materialError}</div>
          ) : null}

          <Button
            block
            color="primary"
            size="large"
            style={{ marginTop: 20 }}
            loading={submitting}
            disabled={uncertain || uploading}
            onClick={submit}
          >
            {uncertain ? '结果待确认，请先查看记录' : '提交申请'}
          </Button>
          {uncertain ? (
            <Button block fill="outline" style={{ marginTop: 8 }} onClick={() => navigate('/qj', { replace: true })}>
              查看请假记录
            </Button>
          ) : null}
          <div style={{ marginTop: 8, fontSize: 12, color: 'var(--jm-ink-3)', textAlign: 'center' }}>
            证明材料将随申请一起提交，提交后由辅导员审核。
          </div>
        </div>
      )}
    </SubPage>
  )
}
