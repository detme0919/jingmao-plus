/**
 * 应用类型入口。
 *
 * - generated.ts：由 scripts/check-contract.mjs 从 Rust DTO 自动生成，禁止手工修改。
 *   Rust 侧改字段后运行 npm run contract:check -- --write 重新生成。
 * - 本文件：只放「Rust 侧不是 DTO」的纯前端类型，以及对生成类型的增量扩展。
 */
import type { Course as CourseDto, CourseTable as CourseTableDto, Person } from './generated'

export type {
  Beacon,
  CourseDay,
  KqAuth,
  KqLoginResult,
  KqProfile,
  KqRecord,
  KqRecordPage,
  LeaveConfig,
  LeavePage,
  LeaveRecord,
  LoginStart,
  OptionItem,
  Person,
  QjDictItem,
  QjDicts,
  QjRecord
} from './generated'

/**
 * 课表单元格。
 * Rust DTO 只描述服务端下发的字段；手动加课与本地合并会补上 id / manual / day。
 */
export interface Course extends CourseDto {
  /** 手动课程的唯一 id（服务端课程无此字段） */
  id?: string
  /** 是否为本地手动添加的课程 */
  manual?: boolean
  /** 星期标签（仅手动课程使用） */
  day?: string
}

/** 课表。Rust DTO 之外的前端增量字段。 */
export interface CourseTable extends CourseTableDto {
  /** 校区代码 */
  pv?: number
  /** 班级值（链接导入时用于识别课表缓存） */
  classValue?: string
  /** 缓存写入时间戳 */
  savedAt?: number
  /** 当前周次（用户选择） */
  currentWeek?: number
  /** 真实周次（按校历推算） */
  realWeek?: number
}

/** 个人信息缓存：附带该次登录的时间戳，用于判断缓存是否仍属于当前登录态 */
export interface PersonCache extends Person {
  /** 对应登录记录的 savedAt（毫秒） */
  savedAt: number
}

/** 统一认证 token 记录（本地存储形状，非服务端 DTO） */
export interface TokenRecord {
  token: string
  /** 考勤是否随统一认证自动登录 */
  kqAutoLogin?: boolean
  /** 是否记住凭据 */
  rememberCredentials?: boolean
  /** 业务入口地址 */
  url: string
  /** 有效期（秒） */
  expire: number
  /** 保存时间戳（毫秒） */
  savedAt: number
}

/** 剪贴板中识别到的登记链接 */
export interface RegisterLink extends TokenRecord {
  ok: boolean
}

/** 手动添加的课程 */
export interface ManualCourse {
  id: string
  name: string
  day: string
  period: string
  room?: string
  teacher?: string
  weeksText?: string
  weeks?: number[]
}

/** 已绑定的班级 */
export interface CourseSelection {
  collegeValue: string
  collegeName: string
  classValue: string
  className: string
  savedAt?: number
}
