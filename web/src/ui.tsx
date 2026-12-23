import { useEffect, type RefObject, useRef, type MouseEvent, type InputHTMLAttributes } from 'react'
import type { ReactNode } from 'react'
import { Link } from '@tanstack/react-router'
import { ApiError } from './api'

/** Names the browser tab after what is on the page, once that is known. */
export function useTitle(title: string | undefined) {
  useEffect(() => {
    if (title) document.title = `${title} – Engramstack`
  }, [title])
}

export function ErrorNote({ error }: { error: unknown }) {
  if (!error) return null
  return (
    <p className="error" role="alert">
      {error instanceof Error ? error.message : 'Something went wrong.'}
    </p>
  )
}

export function NotFound() {
  useTitle('Not found')
  return (
    <>
      <header className="toolbar">
        <h1>Not found</h1>
      </header>
      <div className="empty">
        <p>There’s nothing at this address. It may have been removed from your library.</p>
        <p>
          <Link to="/" className="pill action">
            Go to your collection
          </Link>
        </p>
      </div>
    </>
  )
}

/** For a page that cannot be shown at all. */
export function PageError({ error }: { error: unknown }) {
  if (error instanceof ApiError && error.status === 404) return <NotFound />
  return <ErrorNote error={error} />
}

export function Loading() {
  return <p className="quiet">Loading</p>
}

export function Empty({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="empty">
      <h2>{title}</h2>
      {children}
    </div>
  )
}

export function duration(ms: number | null) {
  if (!ms) return ''
  const s = Math.round(ms / 1000)
  const [h, m] = [Math.floor(s / 3600), Math.floor((s % 3600) / 60)]
  const ss = String(s % 60).padStart(2, '0')
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`
}

export const plural = (n: number, one: string, many = `${one}s`) =>
  `${n.toLocaleString()} ${n === 1 ? one : many}`

/** Closes a popover on a press outside it, or on Escape. */
export function useDismiss(open: boolean, box: RefObject<HTMLElement | null>, close: () => void) {
  useEffect(() => {
    if (!open) return
    const outside = (e: PointerEvent) => !box.current?.contains(e.target as Node) && close()
    const escape = (e: KeyboardEvent) => e.key === 'Escape' && close()
    document.addEventListener('pointerdown', outside)
    document.addEventListener('keydown', escape)
    return () => {
      document.removeEventListener('pointerdown', outside)
      document.removeEventListener('keydown', escape)
    }
  })
}

/** A dialog shown over the page as soon as it is rendered. Escape or a press outside closes it. */
export function useModal(onClose: () => void) {
  const dialog = useRef<HTMLDialogElement>(null)
  // A press that starts inside and ends outside, as when selecting text, does not dismiss.
  const pressedOutside = useRef(false)
  const outside = (e: MouseEvent) => {
    const box = dialog.current!.getBoundingClientRect()
    return (
      e.clientX < box.left || e.clientX > box.right || e.clientY < box.top || e.clientY > box.bottom
    )
  }
  useEffect(() => {
    if (!dialog.current!.open) dialog.current!.showModal()
  }, [])
  const modal = {
    ref: dialog,
    onClose,
    onPointerDown: (e: MouseEvent) => void (pressedOutside.current = outside(e)),
    // Enter on a button reports no position, and is not a click outside.
    onClick: (e: MouseEvent) => {
      if (pressedOutside.current && e.detail > 0 && outside(e)) dialog.current!.close()
    },
  }
  return { dialog, modal }
}

/** A search box with a × that empties it and keeps the cursor there. */
export function Clearable({
  value,
  onValue,
  inputRef,
  className,
  ...rest
}: Omit<InputHTMLAttributes<HTMLInputElement>, 'value' | 'onChange' | 'type'> & {
  value: string
  onValue: (value: string) => void
  inputRef?: RefObject<HTMLInputElement | null>
}) {
  const own = useRef<HTMLInputElement>(null)
  const input = inputRef ?? own
  return (
    <div className={`clearable${value ? ' has-text' : ''}${className ? ` ${className}` : ''}`}>
      <input {...rest} ref={input} type="search" value={value} onChange={(e) => onValue(e.target.value)} />
      <button
        type="button"
        className="clear"
        aria-label="Clear"
        tabIndex={value ? 0 : -1}
        onClick={() => {
          onValue('')
          input.current?.focus()
        }}
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M4 4l8 8M12 4l-8 8" />
        </svg>
      </button>
    </div>
  )
}
