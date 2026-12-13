import { useRef, useState, type PointerEvent } from 'react'
import { type Release } from './api'
import { ListenedDialog } from './ListenedDialog'
import { useChange, useStatuses } from './releases'
import { lands, SiteLink } from './sites'
import { ErrorNote, useDismiss } from './ui'

/** Everything that can be done with a release from its card, behind one button. */
export function ReleaseMenu({ release }: { release: Release }) {
  const [open, setOpen] = useState(false)
  const [buying, setBuying] = useState(false)
  const [hearing, setHearing] = useState(false)
  const menu = useRef<HTMLDivElement>(null)
  const toggle = useRef<HTMLButtonElement>(null)
  const statuses = useStatuses()
  const change = useChange()
  const listened = statuses.data?.find((s) => s.builtin === 'listened')?.id
  // A mouse opens the stores by resting on Purchase. Leaving waits a moment, so that a path
  // cutting the corner towards them does not shut them. Touch and keys open them with a press.
  const leaving = useRef<number>(undefined)
  const hover = (over: boolean) => (e: PointerEvent) => {
    if (e.pointerType !== 'mouse') return
    window.clearTimeout(leaving.current)
    if (over) setBuying(true)
    else leaving.current = window.setTimeout(() => setBuying(false), 250)
  }
  const close = () => {
    window.clearTimeout(leaving.current)
    setOpen(false)
    setBuying(false)
  }
  useDismiss(open, menu, () => {
    // Keyboard users go back to where they were.
    if (menu.current?.contains(document.activeElement)) toggle.current?.focus()
    close()
  })

  // Hangs from the button's left, or from its right where it would leave the screen.
  const place = (panel: HTMLDivElement | null) => {
    if (!panel) return
    panel.classList.toggle('to-left', panel.getBoundingClientRect().right > window.innerWidth - 8)
    panel.scrollIntoView({ block: 'nearest' })
  }

  // The stores open beside the menu: to the right, or to the left where that would leave the
  // screen. A phone has room for neither, so there they open underneath.
  const beside = (items: HTMLDivElement | null) => {
    const wrap = items?.parentElement
    const panel = items?.closest('.menu-panel')?.getBoundingClientRect()
    if (!items || !wrap || !panel) return
    const room = parseFloat(getComputedStyle(items).getPropertyValue('--width')) + 14
    const right = panel.right + room <= window.innerWidth
    wrap.classList.toggle('right', right)
    wrap.classList.toggle('left', !right && panel.left - room >= 0)
  }

  return (
    <div className="release-menu" ref={menu}>
      <button
        ref={toggle}
        className="card-more"
        aria-expanded={open}
        aria-label={`Actions for ${release.title}`}
        onClick={() => (open ? close() : setOpen(true))}
      >
        <svg viewBox="0 0 16 16" aria-hidden="true">
          <path d="M3.5 8h.01M8 8h.01M12.5 8h.01" />
        </svg>
      </button>
      {open && (
        <div className="menu-panel" ref={place}>
          <div role="group" aria-label="Status">
            {statuses.data?.map((s) => (
              <button
                key={s.id}
                aria-pressed={release.status_id === s.id}
                disabled={change.isPending}
                onClick={() => {
                  close()
                  if (release.status_id === s.id) return
                  if (s.id === listened) setHearing(true)
                  else change.mutate({ id: release.id, status_id: s.id })
                }}
              >
                Mark as {s.builtin ? s.name.toLowerCase() : s.name}
              </button>
            ))}
          </div>
          <div>
            {release.buy && release.buy.length > 0 && (
              <div className="submenu-wrap" onPointerEnter={hover(true)} onPointerLeave={hover(false)}>
                <button
                  className="submenu"
                  aria-expanded={buying}
                  // A mouse has opened them already, and a click should not take them away.
                  onClick={(e) =>
                    setBuying((e.nativeEvent as globalThis.PointerEvent).pointerType === 'mouse' || !buying)
                  }
                >
                  Purchase
                  <svg viewBox="0 0 16 16" aria-hidden="true">
                    <path d="m6 4 4 4-4 4" />
                  </svg>
                </button>
                {buying && (
                  <div className="submenu-items" ref={beside}>
                    {release.buy.map((b) => (
                      <SiteLink key={b.store} site={b.store} href={b.url} onClick={close}>
                        {b.store}
                        {lands[b.to]}
                      </SiteLink>
                    ))}
                  </div>
                )}
              </div>
            )}
            <a
              href={`https://musicbrainz.org/release-group/${release.id}`}
              target="_blank"
              rel="noreferrer noopener"
              onClick={close}
            >
              View on MusicBrainz
            </a>
          </div>
          <div>
            <button
              disabled={change.isPending}
              onClick={() => {
                close()
                change.mutate({ id: release.id, wishlisted: !release.wishlisted })
              }}
            >
              {release.wishlisted ? 'Remove from wishlist' : 'Add to wishlist'}
            </button>
          </div>
        </div>
      )}
      <ErrorNote error={change.error} />
      {hearing && listened !== undefined && (
        <ListenedDialog release={release} status={listened} onClose={() => setHearing(false)} />
      )}
    </div>
  )
}
