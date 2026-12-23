import { useEffect, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { Button, Picker, Toast } from 'antd-mobile'
import SubPage from '@/components/SubPage'
import { api } from '@/api'
import { storeApi, type CourseSelection } from '@/api/store'
import type { OptionItem } from '@/types'

/** 选择班级：院系 → 班级 两级选择（WebForms 回传在 Rust 侧完成） */
export default function CourseBindPage() {
  const navigate = useNavigate()
  const [colleges, setColleges] = useState<OptionItem[]>([])
  const [classes, setClasses] = useState<OptionItem[]>([])
  const [collegeIdx, setCollegeIdx] = useState<number | null>(null)
  const [classIdx, setClassIdx] = useState<number | null>(null)
  const [loading, setLoading] = useState(false)
  const [loadingCls, setLoadingCls] = useState(false)

  // 下标可能因列表刷新而失效，取值时统一兜底
  const selectedCollege = collegeIdx !== null ? colleges[collegeIdx] : undefined
  const selectedClass = classIdx !== null ? classes[classIdx] : undefined

  useEffect(() => {
    let alive = true
    setLoading(true)
    api
      .courseColleges()
      .then((items) => {
        if (alive) setColleges(items)
      })
      .catch((e) => Toast.show({ content: String(e) }))
      .finally(() => {
        if (alive) setLoading(false)
      })
    return () => {
      alive = false
    }
  }, [])

  const pickCollege = async (value: string[] | null) => {
    if (!value) return
    const idx = colleges.findIndex((c) => c.value === value[0])
    const college = colleges[idx]
    if (!college) return
    setCollegeIdx(idx)
    setClassIdx(null)
    setClasses([])
    setLoadingCls(true)
    try {
      setClasses(await api.courseClasses(college.value))
    } catch (e) {
      Toast.show({ content: String(e) })
    } finally {
      setLoadingCls(false)
    }
  }

  const submit = async () => {
    if (!selectedCollege || !selectedClass) return
    const sel: CourseSelection = {
      collegeValue: selectedCollege.value,
      collegeName: selectedCollege.label,
      classValue: selectedClass.value,
      className: selectedClass.label,
      savedAt: Date.now()
    }
    await storeApi.setCourseSelection(sel)
    await storeApi.clearCourseAuth()
    await storeApi.clearCourseCache()
    Toast.show({ content: `已绑定 ${sel.className}` })
    setTimeout(() => navigate('/', { replace: true }), 500)
  }

  return (
    <SubPage title="选择班级">
      <div className="app-card" style={{ padding: 20 }}>
        <div className="jm-field-label">院系</div>
        <Picker
          columns={[colleges.map((c) => ({ label: c.label, value: c.value }))]}
          onConfirm={(val) => pickCollege(val.map(String))}
          value={selectedCollege ? [selectedCollege.value] : undefined}
        >
          {(items, actions) => (
            <div
              className={'jm-picker-value' + (items[0] ? '' : ' jm-picker-value--empty')}
              onClick={() => actions.open()}
            >
              {items[0]?.label ?? (loading ? '加载院系中…' : '点击选择院系')}
            </div>
          )}
        </Picker>

        <div className="jm-field-label" style={{ marginTop: 16 }}>
          班级
        </div>
        <Picker
          columns={[classes.map((c) => ({ label: c.label, value: c.value }))]}
          onConfirm={(val) => setClassIdx(classes.findIndex((c) => c.value === String(val[0])))}
          value={selectedClass ? [selectedClass.value] : undefined}
        >
          {(items, actions) => (
            <div
              className={'jm-picker-value' + (items[0] ? '' : ' jm-picker-value--empty')}
              onClick={() => (collegeIdx === null ? Toast.show({ content: '请先选择院系' }) : actions.open())}
            >
              {items[0]?.label ?? (loadingCls ? '加载班级中…' : '点击选择班级')}
            </div>
          )}
        </Picker>

        <Button
          block
          color="primary"
          size="large"
          style={{ marginTop: 24 }}
          disabled={collegeIdx === null || classIdx === null}
          onClick={submit}
        >
          导入课表
        </Button>
        <div style={{ marginTop: 12, fontSize: 12, color: 'var(--jm-ink-3)', textAlign: 'center' }}>
          数据来自学校公众号课表查询页，仅保存在本机。
        </div>
      </div>
    </SubPage>
  )
}
