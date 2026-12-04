import type { CSSProperties, ReactNode } from 'react'

export interface IconProps {
  size?: number
  color?: string
  strokeWidth?: number
  style?: CSSProperties
  className?: string
}

/**
 * 线性图标基座：统一 24×24 viewBox、圆头圆角描边。
 * 全部自绘 SVG，不引入额外图标库（与项目原有三枚 Tab 图标同一视觉语言）。
 */
function Svg({
  size = 22,
  color = 'currentColor',
  strokeWidth = 1.8,
  style,
  className,
  children
}: IconProps & { children: ReactNode }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke={color}
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      className={className}
      style={{ display: 'inline-block', verticalAlign: 'middle', flex: 'none', ...style }}
    >
      {children}
    </svg>
  )
}

/* ---------------- 底部 Tab ---------------- */

/** 课表 */
export function CalendarIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <rect x="3.5" y="5" width="17" height="15.5" rx="2.5" />
      <path d="M3.5 9.5h17M8 3v3.5M16 3v3.5" />
      <path d="M7.5 13.5h3M7.5 17h6" />
    </Svg>
  )
}

/** 工具箱 */
export function GridIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <rect x="4" y="4" width="7" height="7" rx="2" />
      <rect x="13" y="4" width="7" height="7" rx="2" />
      <rect x="4" y="13" width="7" height="7" rx="2" />
      <rect x="13" y="13" width="7" height="7" rx="2" />
    </Svg>
  )
}

/** 我的 */
export function UserIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <circle cx="12" cy="8" r="3.6" />
      <path d="M4.8 20c1.2-3.4 3.9-5.2 7.2-5.2s6 1.8 7.2 5.2" />
    </Svg>
  )
}

/* ---------------- 业务/服务入口 ---------------- */

/** 设置（齿轮）：内圆 + 外环 + 8 个径向齿 */
export function SettingsIcon({
  size = 22,
  color = 'currentColor',
  strokeWidth = 1.8,
  style,
  className
}: IconProps) {
  const teeth = 8
  const rIn = 7.2
  const rOut = 9.5
  return (
    <Svg size={size} color={color} strokeWidth={strokeWidth} style={style} className={className}>
      <circle cx="12" cy="12" r="3.1" />
      <circle cx="12" cy="12" r={rIn} />
      {Array.from({ length: teeth }, (_, i) => {
        const a = (i * 2 * Math.PI) / teeth - Math.PI / 2
        return (
          <line
            key={i}
            x1={Number((12 + Math.cos(a) * rIn).toFixed(2))}
            y1={Number((12 + Math.sin(a) * rIn).toFixed(2))}
            x2={Number((12 + Math.cos(a) * rOut).toFixed(2))}
            y2={Number((12 + Math.sin(a) * rOut).toFixed(2))}
          />
        )
      })}
    </Svg>
  )
}

/** 主题（月牙） */
export function MoonIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <path d="M20.6 13.4A8.8 8.8 0 1 1 10.7 3.4a6.9 6.9 0 0 0 9.9 10z" />
    </Svg>
  )
}

/** 浅色（太阳） */
export function SunIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <circle cx="12" cy="12" r="4.2" />
      <path d="M12 2.4v2.3M12 19.3v2.3M2.4 12h2.3M19.3 12h2.3M5.3 5.3l1.6 1.6M17.1 17.1l1.6 1.6M18.7 5.3l-1.6 1.6M6.9 17.1l-1.6 1.6" />
    </Svg>
  )
}

/** 跟随系统（半明半暗） */
export function AutoThemeIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <circle cx="12" cy="12" r="8.4" />
      <path d="M12 3.6a8.4 8.4 0 0 1 0 16.8z" fill="currentColor" stroke="none" />
    </Svg>
  )
}

/** 关于 / 信息 */
export function InfoIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <circle cx="12" cy="12" r="8.8" />
      <path d="M12 11.2v5.3" />
      <path d="M12 7.9h.01" />
    </Svg>
  )
}

/** 数据管理（数据库柱体） */
export function DatabaseIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <ellipse cx="12" cy="6" rx="7" ry="2.8" />
      <path d="M5 6v6c0 1.55 3.13 2.8 7 2.8s7-1.25 7-2.8V6" />
      <path d="M5 12v6c0 1.55 3.13 2.8 7 2.8s7-1.25 7-2.8v-6" />
    </Svg>
  )
}

/** 链接（剪贴板登记链接） */
export function LinkIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <path d="M10.2 13.8a4.2 4.2 0 0 0 6.34.45l2.52-2.52a4.2 4.2 0 0 0-5.94-5.94l-1.44 1.43" />
      <path d="M13.8 10.2a4.2 4.2 0 0 0-6.34-.45L4.94 12.27a4.2 4.2 0 0 0 5.94 5.94l1.43-1.43" />
    </Svg>
  )
}

/** 出校登记（门 + 向外箭头） */
export function ExitIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <path d="M14.4 8.2V6.4a2 2 0 0 0-2-2H6.6a2 2 0 0 0-2 2v11.2a2 2 0 0 0 2 2h5.8a2 2 0 0 0 2-2v-1.8" />
      <path d="M10.6 12H20" />
      <path d="M17.2 9.2 20 12l-2.8 2.8" />
    </Svg>
  )
}

/** 打卡考勤（定位点） */
export function PinIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <path d="M12 21c4.1-4.2 6.2-7.4 6.2-10.4a6.2 6.2 0 1 0-12.4 0C5.8 13.6 7.9 16.8 12 21z" />
      <circle cx="12" cy="10.4" r="2.4" />
    </Svg>
  )
}

/** 时钟（签到时间 / 出入校时段） */
export function ClockIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <circle cx="12" cy="12" r="8.6" />
      <path d="M12 7.2V12l3.3 2" />
    </Svg>
  )
}

/** 学生请假（文档 + 文字行） */
export function DocIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <path d="M13.6 3.4H7.4a2 2 0 0 0-2 2v13.2a2 2 0 0 0 2 2h9.2a2 2 0 0 0 2-2V8.4z" />
      <path d="M13.4 3.4v5h5.2" />
      <path d="M8.6 12.8h6.4M8.6 16.4h4.2" />
    </Svg>
  )
}

/** 提示 / 出错 */
export function AlertIcon({ size = 22, color = 'currentColor', style, className }: IconProps) {
  return (
    <Svg size={size} color={color} style={style} className={className}>
      <circle cx="12" cy="12" r="8.8" />
      <path d="M12 7.6v5.4" />
      <path d="M12 16.4h.01" />
    </Svg>
  )
}

/* ---------------- 容器 ---------------- */

/**
 * 列表项前缀图标底板：柔和品牌色圆角方块，统一 30px 视觉重量。
 * 图标默认 currentColor，直接继承底板的前景色。
 */
export function IconTile({
  size = 30,
  tone = 'brand',
  children
}: {
  size?: number
  tone?: 'brand' | 'muted'
  children: ReactNode
}) {
  return (
    <span
      className="jm-icon-tile"
      data-tone={tone}
      style={{ width: size, height: size, borderRadius: Math.round(size * 0.33) }}
    >
      {children}
    </span>
  )
}