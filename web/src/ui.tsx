import { useEffect, type RefObject } from 'react'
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
