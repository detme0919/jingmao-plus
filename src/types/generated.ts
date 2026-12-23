// 本文件由 scripts/check-contract.mjs 自动生成，请勿手工修改。
//
// 契约来源：src-tauri/src 下所有 #[derive(Serialize)] 的 Rust DTO。
// 修改 Rust 字段后请运行：node scripts/check-contract.mjs --write

/** Rust: Beacon */
export interface Beacon {
  uuid: string
  major: number
  minor: number
  rssi: number
  txpower: number
  address: string
  name: string
}

/** Rust: Course */
export interface Course {
  name: string
  period: string
  weeksText: string
  weeks: number[]
  room: string
  teacher: string
}

/** Rust: CourseDay */
export interface CourseDay {
  label: string
  name: string
  order: number
  courses: Course[]
}

/** Rust: CourseTable */
export interface CourseTable {
  className: string
  days: CourseDay[]
}

/** Rust: KqAuth */
export interface KqAuth {
  token: string
  savedAt: number
  expiresAt: number | null
}

/** Rust: KqLoginResult */
export interface KqLoginResult {
  token: string
  expiresAt: number | null
  name: string
  className: string
}

/** Rust: KqProfile */
export interface KqProfile {
  idnum: string
  name: string
  className: string
  academy: string
}

/** Rust: KqRecord */
export interface KqRecord {
  time: string
  title: string
  typeName: string
  position: string
  status: string
}

/** Rust: KqRecordPage */
export interface KqRecordPage {
  records: KqRecord[]
  page: number
  pageSize: number
  total: number
  totalPages: number
}

/** Rust: LeaveConfig */
export interface LeaveConfig {
  outSchoolTime: string
  inSchoolTime: string
  advanceDays: number
}

/** Rust: LeavePage */
export interface LeavePage {
  list: LeaveRecord[]
  totalPage: number
}

/** Rust: LeaveRecord */
export interface LeaveRecord {
  id: string
  beginTime: string
  endTime: string
  reason: string
  destination: string
  trafficWay: string
  status: string
}

/** Rust: LoginStart */
export interface LoginStart {
  needCaptcha: boolean
  image: string
}

/** Rust: OptionItem */
export interface OptionItem {
  value: string
  label: string
}

/** Rust: Person */
export interface Person {
  name: string
  idnum: string
  academy: string
  specialty: string
  className: string
  avatar: string
}

/** Rust: QjDictItem */
export interface QjDictItem {
  id: string
  name: string
}

/** Rust: QjDicts */
export interface QjDicts {
  leaveTypes: QjDictItem[]
  natures: QjDictItem[]
}

/** Rust: QjRecord */
export interface QjRecord {
  sqbh: string
  leaveType: string
  nature: string
  beginDate: string
  endDate: string
  beginTime: string
  endTime: string
  days: number
  reason: string
  audit: string
  returned: boolean
  cancelStatus: string
  applyDate: string
  year: string
  term: string
}
