import { useEffect, useRef, useState, type FormEvent, type MouseEvent } from 'react'
import { Sleeve } from './AlbumGrid'
import { useChange } from './releases'
import { ErrorNote } from './ui'

/** Asks for a note and about the wishlist before a release is recorded as listened to. */
export function ListenedDialog({
  release,
  status,
  draft = '',
  onDone,
  onClose,
}: {
  release: { id: string; title: string; wishlisted: boolean; cover_id: number | null }
  /** The ID of the "Listened" status. */
  status: number
  /** A note already started elsewhere on the page. */
  draft?: string
  onDone?: () => void
  onClose: () => void
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  const change = useChange()
  const [note, setNote] = useState(draft)
  const [wishlisted, setWishlisted] = useState(release.wishlisted)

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

  const save = (e: FormEvent) => {
    e.preventDefault()
    change.mutate(
      {
        id: release.id,
        status_id: status,
        // Sent only when changed, so that the history does not record what was already so.
        wishlisted: wishlisted === release.wishlisted ? undefined : wishlisted,
        note,
      },
      {
        onSuccess: () => {
          onDone?.()
          onClose()
        },
      },
    )
  }

  return (
    <dialog
      ref={dialog}
      className="modal"
      aria-labelledby="listened-title"
      onClose={onClose}
      onPointerDown={(e) => (pressedOutside.current = outside(e))}
      // Enter on a button reports no position, and is not a click outside.
      onClick={(e) => pressedOutside.current && e.detail > 0 && outside(e) && dialog.current!.close()}
    >
      <Sleeve album={release} />
      <form onSubmit={save}>
        <h2 id="listened-title">Listened to {release.title}</h2>
        <label>
          Notes
          <textarea
            value={note}
            onChange={(e) => setNote(e.target.value)}
            maxLength={2000}
            rows={4}
            placeholder="Optional"
            autoFocus
          />
        </label>
        <label className="switch">
          <input
            type="checkbox"
            role="switch"
            checked={wishlisted}
            onChange={(e) => setWishlisted(e.target.checked)}
          />
          Wishlist it
        </label>
        <ErrorNote error={change.error} />
        <div className="modal-actions">
          <button type="button" onClick={() => dialog.current!.close()}>
            Cancel
          </button>
          <button className="primary" disabled={change.isPending}>
            Mark listened
          </button>
        </div>
      </form>
    </dialog>
  )
}
