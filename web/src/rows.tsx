import type { ReactNode } from 'react'
import { Glyph, type GlyphName } from './icons'

/** A box of settings: a heading, then lists of lines. */
export function Box({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="box side">
      <h2>{title}</h2>
      {children}
    </section>
  )
}

function Name({ children, hint }: { children: ReactNode; hint?: ReactNode }) {
  return (
    <span className="side-name">
      {children}
      {hint && <small>{hint}</small>}
    </span>
  )
}

/** A line saying something, with its number or button at the end. */
export function Row({
  icon,
  hint,
  end,
  children,
}: {
  icon: GlyphName
  hint?: ReactNode
  end?: ReactNode
  children: ReactNode
}) {
  return (
    <li className="side-row">
      <Glyph name={icon} />
      <Name hint={hint}>{children}</Name>
      {end}
    </li>
  )
}

/** A line with its control, the whole of it a label. */
export function Field({
  icon,
  label,
  hint,
  children,
}: {
  icon: GlyphName
  label: string
  hint?: string
  children: ReactNode
}) {
  return (
    <li>
      <label className="side-row">
        <Glyph name={icon} />
        <Name hint={hint}>{label}</Name>
        {children}
      </label>
    </li>
  )
}

export function Switch({
  icon,
  label,
  on,
  set,
}: {
  icon: GlyphName
  label: string
  on: boolean
  set: (on: boolean) => void
}) {
  return (
    <li>
      <label className="side-row switch">
        <Glyph name={icon} />
        <Name>{label}</Name>
        <input type="checkbox" role="switch" checked={on} onChange={(e) => set(e.target.checked)} />
      </label>
    </li>
  )
}

/** A line that does something. */
export function Action({
  icon,
  end,
  children,
  ...button
}: {
  icon: GlyphName
  end?: ReactNode
  children: ReactNode
} & React.ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <li>
      <button type="button" className="side-row" {...button}>
        <Glyph name={icon} />
        <Name>{children}</Name>
        {end}
      </button>
    </li>
  )
}

/** A line that opens to show what it takes. */
export function Fold({
  icon,
  label,
  children,
}: {
  icon: GlyphName
  label: string
  children: ReactNode
}) {
  return (
    <li>
      <details>
        <summary className="side-row">
          <Glyph name={icon} />
          <Name>{label}</Name>
          <Glyph name="open" />
        </summary>
        <div className="inside">{children}</div>
      </details>
    </li>
  )
}
