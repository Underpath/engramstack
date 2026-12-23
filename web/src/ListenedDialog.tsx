import { useState, type FormEvent } from 'react'
import { Sleeve } from './AlbumGrid'
import { useChange } from './releases'
import { ErrorNote, useModal } from './ui'

/** Asks for a note, and what next, before a release is recorded as listened to. Something not
 *  owned must be wanted or set aside. */
export function ListenedDialog({
  release,
  status,
  draft = '',
  onDone,
  onClose,
}: {
  release: {
    id: string
    title: string
    wishlisted: boolean
    set_aside: boolean
    album_id: number | null
    held: string | null
    cover_id: number | null
  }
  /** The ID of the "Listened" status. */
  status: number
  /** A note already started elsewhere on the page. */
  draft?: string
  onDone?: () => void
  onClose: () => void
}) {
  const { dialog, modal } = useModal(onClose)
  const change = useChange()
  const [note, setNote] = useState(draft)
  const [wishlisted, setWishlisted] = useState(release.wishlisted)
  const owned = release.album_id !== null || release.held !== null
  const [next, setNext] = useState<'wishlist' | 'aside' | null>(
    release.set_aside ? 'aside' : release.wishlisted ? 'wishlist' : null,
  )

  const save = (e: FormEvent) => {
    e.preventDefault()
    change.mutate(
      {
        id: release.id,
        status_id: status,
        // Sent only when changed, so that the history does not record what was already so.
        wishlisted: owned
          ? wishlisted === release.wishlisted
            ? undefined
            : wishlisted
          : next === 'wishlist' && !release.wishlisted
            ? true
            : undefined,
        set_aside: !owned && next === 'aside' ? true : undefined,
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
    <dialog {...modal} className="modal" aria-labelledby="listened-title">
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
        {owned ? (
          <label className="switch">
            <input
              type="checkbox"
              role="switch"
              checked={wishlisted}
              onChange={(e) => setWishlisted(e.target.checked)}
            />
            Wishlist it
          </label>
        ) : (
          <fieldset>
            <legend>What next?</legend>
            <div className="next-choices">
              <button type="button" aria-pressed={next === 'wishlist'} onClick={() => setNext('wishlist')}>
                Wishlist it
                <span>You want to own it. It goes on your wishlist.</span>
              </button>
              <button type="button" aria-pressed={next === 'aside'} onClick={() => setNext('aside')}>
                Set it aside
                <span>You do not want it. It leaves New and stays on the artist’s page.</span>
              </button>
            </div>
          </fieldset>
        )}
        <ErrorNote error={change.error} />
        <div className="modal-actions">
          <button type="button" onClick={() => dialog.current!.close()}>
            Cancel
          </button>
          <button className="primary" disabled={change.isPending || (!owned && next === null)}>
            Mark listened
          </button>
        </div>
      </form>
    </dialog>
  )
}
