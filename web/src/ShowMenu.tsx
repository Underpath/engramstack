import { useEffect, useId, useRef, useState } from 'react'

/** A pill that opens a short list of views, each with a line saying what it shows. */
export function ShowMenu({
  label,
  options,
  value,
  onChange,
}: {
  label: string
  options: readonly (readonly [key: string, name: string, about: string])[]
  value: string
  onChange: (key: string) => void
}) {
  const [open, setOpen] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  const id = useId()
  const current = options.find(([key]) => key === value) ?? options[0]

  useEffect(() => {
    if (!open) return
    const away = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false)
    }
    const escape = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOpen(false)
        root.current?.querySelector('button')?.focus()
      }
    }
    document.addEventListener('pointerdown', away)
    document.addEventListener('keydown', escape)
    return () => {
      document.removeEventListener('pointerdown', away)
      document.removeEventListener('keydown', escape)
    }
  }, [open])

  return (
    <div className="show-menu" ref={root}>
      <button
        type="button"
        className="pill"
        aria-haspopup="true"
        aria-expanded={open}
        aria-controls={id}
        onClick={() => setOpen(!open)}
      >
        <span className="quiet">{label}</span>
        {current[1]}
        <svg viewBox="0 0 12 12" aria-hidden="true">
          <path d="M2.5 4.5 6 8l3.5-3.5" />
        </svg>
      </button>
      {open && (
        <ul id={id}>
          {options.map(([key, name, about]) => (
            <li key={key}>
              <button
                type="button"
                aria-pressed={key === value}
                onClick={() => {
                  onChange(key)
                  setOpen(false)
                }}
              >
                <span>
                  {name}
                  <small>{about}</small>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
